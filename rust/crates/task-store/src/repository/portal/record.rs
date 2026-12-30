use super::super::{
    EventOrigin, REVIEW, Repository, Selection, StoreError, SyncBatch, delivery, encode, reconcile,
    sync::merge::merge, timeline,
};
use super::{portal_source, selection};
use crate::decode_task;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::json;
use std::collections::BTreeSet;
use study_task_domain::{Plan, Task, overrides::LINK};

const FAILED: &str = "课程读取失败";
const MAX_COURSE_ROWS: usize = 2_000;

impl Repository {
    pub fn record_portal(
        &mut self,
        id: &str,
        sel: &Selection,
        batch: &SyncBatch,
        started: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<usize, StoreError> {
        let source = portal_source(id).ok_or(StoreError::InvalidData)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if sel.keys.is_empty() || selection::load(&tx, id)? != *sel {
            return Err(StoreError::Conflict);
        }
        let run = record_run(&tx, id, sel, batch, started, now)?;
        let notify = delivery::enabled(&tx)?;
        let mut keys = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for course in &batch.courses {
            // A failed read can report observations, but cannot publish partial rows.
            let (result, issue, expected) = match course.issue {
                None => ("ok", None, course.observed),
                Some(REVIEW) => ("review", Some(REVIEW), course.observed),
                Some(_) => ("failed", Some(FAILED), 0),
            };
            // Observations span all pages of this course, including failed conversions.
            if course.observed > MAX_COURSE_ROWS || course.rows.len() != expected {
                return Err(StoreError::InvalidData);
            }
            let observed = i64::try_from(course.observed).map_err(|_| StoreError::InvalidData)?;
            let saved = i64::try_from(course.rows.len()).map_err(|_| StoreError::InvalidData)?;
            let recording_key = format!("{id}:{}", course.key);
            for (incoming, link) in &course.rows {
                let key = incoming
                    .source_key
                    .as_deref()
                    .ok_or(StoreError::InvalidData)?;
                if incoming.platform_id != id
                    || incoming.source != source
                    || (incoming.recording_course_key != course.key
                        && incoming.recording_course_key != recording_key)
                    || key.len() != 64
                    || !key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    || incoming.id.is_empty()
                    || incoming.revision <= 0
                    || incoming.metadata.keys().any(|field| {
                        field.eq_ignore_ascii_case("Link")
                            || field.eq_ignore_ascii_case("LinkIssue")
                    })
                    || link.is_empty()
                    || !keys.insert(key)
                    || !ids.insert(&incoming.id)
                {
                    return Err(StoreError::InvalidData);
                }
                save_task(&tx, incoming, link, notify, now)?;
            }
            tx.execute(
                "INSERT INTO sync_course_results
                 (sync_run_id,course_key,result,observed_count,saved_count,error_code)
                 VALUES(?,?,?,?,?,?)",
                params![run, course.key, result, observed, saved, issue],
            )?;
        }
        // Even a complete visible list cannot establish that an old task was removed.
        tx.commit()?;
        Ok(keys.len())
    }
}

fn record_run(
    db: &Connection,
    id: &str,
    sel: &Selection,
    batch: &SyncBatch,
    started: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<String, StoreError> {
    if batch.retry.is_some() {
        return Err(StoreError::InvalidData);
    }
    let (result, issue) = if batch.issue.is_some() {
        if !batch.courses.is_empty() {
            return Err(StoreError::InvalidData);
        }
        ("failed", Some("同步失败"))
    } else {
        let mut expected = sel.keys.clone();
        let mut failed = 0;
        let mut review = false;
        for course in &batch.courses {
            if !expected.remove(&course.key) {
                return Err(StoreError::InvalidData);
            }
            match course.issue {
                Some(REVIEW) => review = true,
                Some(_) => failed += 1,
                None => {}
            }
        }
        if !expected.is_empty() || batch.failed_stage.is_some() {
            return Err(StoreError::InvalidData);
        }
        if failed == sel.keys.len() {
            ("failed", Some(FAILED))
        } else if failed > 0 {
            ("partial", Some(FAILED))
        } else if review {
            ("partial", Some(REVIEW))
        } else {
            ("ok", None)
        }
    };
    let run: String = db.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0))?;
    let coverage = json!({
        "selected": sel.keys.len(), "read": batch.courses.len(),
        "requests": batch.requests, "revision": sel.revision,
    });
    db.execute(
        "INSERT INTO sync_runs
         (id,platform_id,started_utc,finished_utc,result,coverage,error_code)
         VALUES(?,?,?,?,?,?,?)",
        params![
            run,
            id,
            started.timestamp_millis(),
            now.timestamp_millis(),
            result,
            coverage.to_string(),
            issue
        ],
    )?;
    Ok(run)
}

fn save_task(
    db: &Connection,
    incoming: &Task,
    link: &[u8],
    notify: bool,
    now: DateTime<Utc>,
) -> Result<(), StoreError> {
    // A fresh local id is normal on resync. Neither identity may name a different task.
    let previous = {
        let mut stmt = db.prepare_cached(
            "SELECT id,revision,source_key,payload FROM tasks WHERE source_key=? OR id=?",
        )?;
        let mut rows = stmt.query(params![incoming.source_key, incoming.id])?;
        if let Some(row) = rows.next()? {
            let old = decode_task(row)?.ok_or(StoreError::InvalidData)?;
            if rows.next()?.is_some()
                || old.source_key != incoming.source_key
                || old.platform_id != incoming.platform_id
                || old.source != incoming.source
                || old.course_key() != incoming.course_key()
            {
                return Err(StoreError::Conflict);
            }
            Some(old)
        } else {
            None
        }
    };
    let task = match &previous {
        Some(old) => merge(old.clone(), incoming, now)?,
        None => incoming.clone(),
    };
    let changed = db.execute(
        "INSERT INTO tasks(id,revision,source_key,payload,protected_link)
         VALUES(?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET
         revision=excluded.revision,payload=excluded.payload,
         protected_link=CASE WHEN ? THEN tasks.protected_link ELSE excluded.protected_link END
         WHERE tasks.source_key=excluded.source_key",
        params![
            task.id,
            task.revision,
            task.source_key,
            encode(&task)?,
            link,
            task.overrides & LINK != 0
        ],
    )?;
    if changed != 1 {
        return Err(StoreError::Conflict);
    }
    timeline::record(db, previous.as_ref(), &task, EventOrigin::Sync)?;
    reconcile(db, &task, now, true)?;
    if previous.is_none() && task.active() && notify {
        let plan = Plan::new_task(&task, now);
        db.execute(
            "INSERT INTO reminders(id,task_id,kind,due_utc) VALUES(?,?,?,?)",
            params![plan.id, task.id, plan.kind as u8, plan.due_ms],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{FAILED, REVIEW, Repository, Selection, StoreError, SyncBatch, portal_source};
    use crate::{Change, CourseBatch, EventOrigin, LinkEdit};
    use chrono::{DateTime, TimeDelta, Utc};
    use study_task_domain::{DeadlineKind, Draft, Evidence, State, Task};

    const ID: &str = "yuketang";

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000, 0).unwrap()
    }

    fn select(repo: &mut Repository, id: &str, keys: &str) -> Selection {
        let mut sel = repo.portal_selection(id).unwrap();
        sel.keys = keys.chars().map(|c| c.to_string().repeat(64)).collect();
        repo.select_portal(id, &sel, &Default::default(), now())
            .unwrap()
    }

    fn course(key: &str, source: &str) -> CourseBatch {
        let mut task = Task::manual(
            Draft {
                title: "示例任务".into(),
                platform_id: ID.into(),
                course_name: "示例课程".into(),
                deadline_kind: DeadlineKind::Known,
                deadline_utc: Some(now() + TimeDelta::days(2)),
                ..Default::default()
            },
            now(),
        )
        .unwrap();
        task.source = portal_source(ID).unwrap();
        task.source_key = Some(source.repeat(64));
        task.recording_course_key = key.repeat(64);
        task.deadline_evidence = Evidence::PlatformDate;
        task.observe(Some(State::Pending), "explicit", now());
        CourseBatch {
            key: key.repeat(64),
            observed: 1,
            rows: vec![(task, vec![1])],
            ..Default::default()
        }
    }

    fn record(
        repo: &mut Repository,
        sel: &Selection,
        courses: Vec<CourseBatch>,
    ) -> Result<usize, StoreError> {
        let batch = SyncBatch {
            courses,
            requests: 3,
            ..Default::default()
        };
        repo.record_portal(ID, sel, &batch, now(), now())
    }

    fn counts(repo: &Repository) -> [i64; 5] {
        repo.0
            .query_row(
                "SELECT (SELECT count(*) FROM sync_runs),
                        (SELECT count(*) FROM sync_course_results),
                        (SELECT count(*) FROM tasks),
                        (SELECT count(*) FROM task_events),
                        (SELECT count(*) FROM reminders)",
                [],
                |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]),
            )
            .unwrap()
    }

    #[test]
    fn resync_keeps_manual_fields_and_reconciles_events_and_reminders() {
        let mut repo = Repository::open(":memory:").unwrap();
        repo.set_notifications(true).unwrap();
        let sel = select(&mut repo, ID, "a");
        let first = course("a", "1");
        let id = first.rows[0].0.id.clone();
        assert_eq!(record(&mut repo, &sel, vec![first]).unwrap(), 1);
        let old = repo.visible_task(&id).unwrap().unwrap();
        assert_eq!(old.course_key(), format!("{ID}:{}", "a".repeat(64)));
        assert_eq!(counts(&repo), [1, 1, 1, 1, 3]);

        let mut draft = Draft::from(&old);
        draft.title = "本地标题".into();
        repo.change_with_link(
            &id,
            old.revision,
            Change::Edit(draft),
            LinkEdit::Replace(vec![9]),
            now(),
        )
        .unwrap();
        let mut updated = course("a", "1");
        let task = &mut updated.rows[0].0;
        task.course_name = "课程新名称".into();
        task.observe(Some(State::Completed), "explicit", now());
        record(&mut repo, &sel, vec![updated]).unwrap();
        let saved = repo.visible_task(&id).unwrap().unwrap();
        assert_eq!(saved.title, "本地标题");
        assert_eq!(saved.course_name, "课程新名称");
        assert_eq!(saved.state, State::Completed);
        assert_eq!(repo.link(&saved).unwrap(), Some(vec![9]));
        assert_eq!(repo.timeline(&id).unwrap()[0].origin, EventOrigin::Sync);
        assert_eq!(counts(&repo), [2, 2, 1, 3, 0]);
    }

    #[test]
    fn failure_and_empty_list_keep_old_tasks_while_review_rows_are_saved() {
        let mut repo = Repository::open(":memory:").unwrap();
        let sel = select(&mut repo, ID, "ab");
        let first = course("a", "1");
        let id = first.rows[0].0.id.clone();
        let empty = || CourseBatch {
            key: "b".repeat(64),
            membership_complete: true,
            ..Default::default()
        };
        record(&mut repo, &sel, vec![first, empty()]).unwrap();
        let old = repo.visible_task(&id).unwrap().unwrap();
        let failed = CourseBatch {
            key: "a".repeat(64),
            issue: Some("合成错误详情"),
            observed: 4,
            ..Default::default()
        };
        let mut review = course("b", "2");
        review.issue = Some(REVIEW);
        assert_eq!(record(&mut repo, &sel, vec![review, failed]).unwrap(), 1);
        let failures: i64 = repo
            .0
            .query_row(
                "SELECT count(*) FROM sync_runs r JOIN sync_course_results c ON r.id=c.sync_run_id
                 WHERE r.result='partial' AND r.error_code=?1 AND c.error_code=?1
                   AND c.observed_count=4 AND c.saved_count=0
                   AND json_extract(r.coverage,'$.requests')=3",
                [FAILED],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(failures, 1);
        let mut absent = empty();
        absent.key = "a".repeat(64);
        assert_eq!(record(&mut repo, &sel, vec![absent, empty()]).unwrap(), 0);
        assert!(repo.visible_task(&id).unwrap().unwrap() == old);
        assert_eq!(counts(&repo), [3, 6, 2, 2, 4]);
    }

    #[test]
    fn stale_selection_incomplete_coverage_and_late_conflicts_are_atomic() {
        let mut repo = Repository::open(":memory:").unwrap();
        let stale = select(&mut repo, ID, "ab");
        let sel = select(&mut repo, ID, "ab");
        assert!(matches!(
            record(&mut repo, &stale, vec![course("a", "1"), course("b", "2")]),
            Err(StoreError::Conflict)
        ));
        let mut wrong_platform = course("b", "2");
        wrong_platform.rows[0].0.platform_id = "changjiang".into();
        let mut wrong_course = course("b", "2");
        wrong_course.rows[0].0.recording_course_key = "a".repeat(64);
        let mut missing_link = course("b", "2");
        missing_link.rows[0].1.clear();
        let mut incomplete = course("b", "2");
        incomplete.observed = 2;
        let mut too_many = course("b", "2");
        too_many.rows.clear();
        too_many.issue = Some(FAILED);
        too_many.observed = 2_001;
        let first = course("a", "1");
        let mut duplicate_id = course("b", "2");
        duplicate_id.rows[0].0.id.clone_from(&first.rows[0].0.id);
        for courses in [
            vec![course("a", "1")],
            vec![course("a", "1"), course("a", "2")],
            vec![course("a", "1"), course("c", "2")],
            vec![course("a", "1"), course("b", "1")],
            vec![course("a", "1"), wrong_platform],
            vec![course("a", "1"), wrong_course],
            vec![course("a", "1"), missing_link],
            vec![course("a", "1"), incomplete],
            vec![course("a", "1"), too_many],
            vec![first, duplicate_id],
        ] {
            assert!(matches!(
                record(&mut repo, &sel, courses),
                Err(StoreError::InvalidData)
            ));
            assert_eq!(counts(&repo), [0; 5]);
        }
    }

    #[test]
    fn shared_source_enum_does_not_allow_reusing_another_platforms_key_or_id() {
        let mut repo = Repository::open(":memory:").unwrap();
        let sel = select(&mut repo, ID, "a");
        let original = course("a", "1");
        let id = original.rows[0].0.id.clone();
        record(&mut repo, &sel, vec![original]).unwrap();
        let other = select(&mut repo, "changjiang", "a");
        for source in ["1", "2"] {
            let mut foreign = course("a", source);
            let task = &mut foreign.rows[0].0;
            task.platform_id = "changjiang".into();
            if source == "2" {
                task.id.clone_from(&id);
            }
            let batch = SyncBatch {
                courses: vec![foreign],
                ..Default::default()
            };
            assert!(matches!(
                repo.record_portal("changjiang", &other, &batch, now(), now()),
                Err(StoreError::Conflict)
            ));
            assert_eq!(counts(&repo), [1, 1, 1, 1, 2]);
        }
    }

    #[test]
    fn course_limit_applies_to_the_aggregate_across_pages() {
        let mut repo = Repository::open(":memory:").unwrap();
        let sel = select(&mut repo, ID, "a");
        let mut template = course("a", "1").rows.remove(0).0;
        template.observe(Some(State::Completed), "explicit", now());
        for n in [501, 2_000, 2_001] {
            let rows = (0..n)
                .map(|index| {
                    let mut task = template.clone();
                    task.id = format!("{index:032x}");
                    task.source_key = Some(format!("{index:064x}"));
                    (task, vec![1])
                })
                .collect();
            let page_set = CourseBatch {
                key: "a".repeat(64),
                observed: n,
                rows,
                ..Default::default()
            };
            let result = record(&mut repo, &sel, vec![page_set]);
            if n <= 2_000 {
                assert_eq!(result.unwrap(), n);
            } else {
                assert!(matches!(result, Err(StoreError::InvalidData)));
            }
        }
        assert_eq!(counts(&repo), [2, 2, 2_000, 2_000, 0]);
        let total: i64 = repo
            .0
            .query_row(
                "SELECT sum(saved_count) FROM sync_course_results
                 WHERE observed_count=saved_count",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(total, 2_501);
    }
}
