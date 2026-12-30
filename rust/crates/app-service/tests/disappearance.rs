use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};
use study_task_app::{Protect, pta::*};
use study_task_domain::{Draft, Plan, Task};
use study_task_store::{
    Change, CourseBatch, EventOrigin, LinkEdit, REVIEW, Repository, Selection, StoreError,
    SyncBatch,
};

struct Vault;
impl Protect for Vault {
    fn seal(&self, _: &str) -> Result<Vec<u8>, StoreError> {
        Ok(vec![1])
    }
    fn open(&self, _: &[u8]) -> Result<String, StoreError> {
        unreachable!()
    }
}

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000, 0).unwrap()
}

fn sets(ids: &[u32]) -> Value {
    let items: Vec<_> = ids
        .iter()
        .map(|id| json!({"id":id,"name":format!("练习{id}")}))
        .collect();
    json!({"total":items.len(),"problemSets":items})
}

fn data(url: &str) -> Result<Value, &'static str> {
    if url.ends_with("/current") {
        return Ok(json!({"user":{"id":1}}));
    }
    if url.contains("member-visible") {
        return Ok(json!({"total":2,"userGroups":[
            {"id":1,"type":"STUDENT_USER","name":"甲班"},
            {"id":2,"type":"STUDENT_USER","name":"乙班"}
        ]}));
    }
    if url.contains("filter=") {
        return Ok(sets(&[]));
    }
    if url.contains("user-groups/1?") {
        return Ok(sets(&[11, 12]));
    }
    if url.contains("user-groups/2?") {
        return Ok(sets(&[21]));
    }
    for id in [11, 12, 21] {
        if url.ends_with(&format!("/{id}/exams")) {
            return Ok(json!({"status":"READY","problemSet":{
                "id":id,"name":format!("练习{id}"),"type":"EXERCISE","timeType":"FIXED_TIME",
                "startAt":now(),"endAt":now()+TimeDelta::days(3)
            }}));
        }
    }
    panic!("意外的请求")
}

fn seeded(both: bool) -> (Repository, Selection) {
    let mut repo = Repository::open(":memory:").unwrap();
    repo.set_notifications(true).unwrap();
    let mut catalog = run(data, None, &Vault).catalog.unwrap();
    catalog.retain(|_, name| both || name.as_str() == "甲班");
    let sel = repo
        .select_pta(
            &Selection {
                keys: catalog.into_keys().collect(),
                ..Default::default()
            },
            now(),
        )
        .unwrap();
    let batch = run(data, Some(&sel), &Vault).batch;
    repo.record_pta(&sel, &batch, now(), now()).unwrap();
    (repo, sel)
}

fn task(repo: &Repository, title: &str) -> Task {
    repo.list()
        .unwrap()
        .into_iter()
        .find(|t| t.title == title)
        .unwrap()
}

fn empty(url: &str) -> Result<Value, &'static str> {
    if url.contains("problem-sets/user-groups/") {
        return Ok(sets(&[]));
    }
    data(url)
}

fn extended_deadline(url: &str) -> Result<Value, &'static str> {
    let mut v = data(url)?;
    if url.ends_with("/11/exams") {
        v["problemSet"]["endAt"] = json!(now() + TimeDelta::days(4));
    }
    Ok(v)
}

#[test]
fn sync_timeline_records_creation_deadline_disappearance_and_return_once() {
    let (mut repo, sel) = seeded(false);
    let initial = task(&repo, "练习11");
    let other = task(&repo, "练习12");
    let changed = run(extended_deadline, Some(&sel), &Vault).batch;
    let absent = run(empty, Some(&sel), &Vault).batch;
    let mut sync = |batch: &SyncBatch, minute| {
        let at = initial.updated_at_utc + TimeDelta::minutes(minute);
        repo.record_pta(&sel, batch, initial.updated_at_utc, at)
            .unwrap();
        task(&repo, "练习11")
    };
    let extended = sync(&changed, 1);
    assert_ne!(extended.deadline_utc, initial.deadline_utc);
    sync(&changed, 2);
    let missing = sync(&absent, 3);
    assert!(missing.missing_from_platform());
    sync(&absent, 4);
    let restored = sync(&changed, 5);
    assert!(!restored.missing_from_platform());
    sync(&changed, 6);

    let events = repo.timeline(&initial.id).unwrap();
    let expected = [&restored, &missing, &extended, &initial];
    assert_eq!(events.len(), expected.len());
    for (event, version) in events.iter().zip(expected) {
        assert_eq!(event.origin, EventOrigin::Sync);
        assert_eq!(event.revision, version.revision);
        assert_eq!(event.at, version.updated_at_utc);
        assert!(!event.summary.contains(&initial.title));
    }
    assert_eq!(events[0].summary, "从历史任务恢复");
    assert_eq!(events[1].summary, "移入历史任务");
    assert!(events[2].summary.contains("截止"));
    assert!(events[2].summary.contains('→'));
    assert!(events[3].summary.contains("新增任务"));
    assert!(events[3].summary.contains("待办"));
    // The other task disappeared and returned, but its deadline never changed.
    assert_eq!(repo.timeline(&other.id).unwrap().len(), 3);
}

#[test]
fn empty_list_preserves_edits_and_cancels_unsent_reminders_once() {
    let (mut repo, _) = seeded(false);
    let manual = repo
        .create(
            Draft {
                title: "手动任务".into(),
                course_name: "甲班".into(),
                platform_id: "pta".into(),
                ..Default::default()
            },
            now(),
        )
        .unwrap();
    let sel = repo.selection().unwrap();
    let old = task(&repo, "练习11");
    let edited = repo
        .change_with_link(
            &old.id,
            old.revision,
            Change::Edit(Draft {
                title: "自定名称".into(),
                course_name: "自定课程".into(),
                notes: "保留备注".into(),
                deadline_utc: Some(now() + TimeDelta::days(4)),
                ..Draft::from(&old)
            }),
            LinkEdit::Replace(vec![9]),
            now(),
        )
        .unwrap();
    let claims = repo.claim(now()).unwrap();
    assert_eq!(claims.len(), 2);
    assert_eq!(repo.delivery_states().unwrap().len(), 6);
    let batch = run(empty, Some(&sel), &Vault).batch;
    assert!(batch.courses[0].membership_complete);
    let later = now() + TimeDelta::minutes(1);
    assert_eq!(repo.record_pta(&sel, &batch, now(), later).unwrap(), 0);
    assert!(repo.delivery_states().unwrap().is_empty());
    repo.settle(&claims, true, later).unwrap();
    let mut expected = edited.clone();
    expected.revision += 1;
    expected.updated_at_utc = later;
    expected.metadata.insert("PtaMissing".into(), json!(true));
    assert!(task(&repo, "自定名称") == expected);
    assert!(!expected.active());
    assert_eq!(repo.link(&expected).unwrap(), Some(vec![9]));
    assert!(matches!(
        repo.change(&edited.id, edited.revision, Change::Acknowledge, later),
        Err(StoreError::Conflict)
    ));
    repo.record_pta(&sel, &batch, later, later + TimeDelta::minutes(1))
        .unwrap();
    assert!(task(&repo, "自定名称") == expected);
    assert!(task(&repo, "手动任务") == manual);
    assert!(repo.delivery_states().unwrap().is_empty());

    let returned = run(data, Some(&sel), &Vault).batch;
    repo.record_pta(&sel, &returned, later, later + TimeDelta::minutes(2))
        .unwrap();
    let restored = task(&repo, "自定名称");
    assert_eq!(restored.id, edited.id);
    assert_eq!(restored.notes, edited.notes);
    assert_eq!(restored.deadline_utc, edited.deadline_utc);
    assert_eq!(repo.link(&restored).unwrap(), Some(vec![9]));
    assert!(restored.active());
    assert_eq!(repo.delivery_states().unwrap().len(), 4);
    assert!(
        repo.claim(later + TimeDelta::minutes(2))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn reappearance_restores_plans_and_keeps_sent_history() {
    let (mut repo, sel) = seeded(false);
    let old = task(&repo, "练习12");
    let claims = repo.claim(now()).unwrap();
    repo.settle(&claims, true, now()).unwrap();
    let sent = Plan::new_task(&old, now()).id;
    let batch = run(empty, Some(&sel), &Vault).batch;
    repo.record_pta(&sel, &batch, now(), now()).unwrap();
    let states = repo.delivery_states().unwrap();
    assert_eq!(states.len(), 2);
    assert_eq!(states[&sent], "requested");
    assert!(task(&repo, "练习12").missing_from_platform());

    let batch = run(
        |url| {
            if url.ends_with("/11/exams") {
                return Err(NETWORK);
            }
            data(url)
        },
        Some(&sel),
        &Vault,
    )
    .batch;
    assert_eq!(repo.record_pta(&sel, &batch, now(), now()).unwrap(), 1);
    let restored = task(&repo, "练习12");
    assert_eq!(restored.id, old.id);
    assert!(restored.active() && !restored.metadata.contains_key("PtaMissing"));
    assert!(task(&repo, "练习11").missing_from_platform());
    let states = repo.delivery_states().unwrap();
    assert_eq!(states[&sent], "requested");
    assert_eq!(states.len(), 4);
    for plan in restored.plans(now()) {
        assert_eq!(states[&plan.id], "scheduled");
    }
}

#[test]
fn partial_rows_are_insufficient_but_review_can_be_complete() {
    let (mut repo, sel) = seeded(false);
    let old = task(&repo, "练习12");
    for partial in [true, false] {
        let batch = run(
            |url| {
                if url.contains("user-groups/1?") {
                    return Ok(if partial {
                        sets(&[11, 13])
                    } else {
                        sets(&[11])
                    });
                }
                if url.ends_with("/13/exams") {
                    return Err(NETWORK);
                }
                let mut v = data(url)?;
                if url.ends_with("/11/exams") {
                    v["status"] = json!("UNKNOWN");
                }
                Ok(v)
            },
            Some(&sel),
            &Vault,
        )
        .batch;
        let course = &batch.courses[0];
        assert_eq!(course.issue, Some(if partial { NETWORK } else { REVIEW }));
        assert_eq!(course.membership_complete, !partial);
        assert_eq!(repo.record_pta(&sel, &batch, now(), now()).unwrap(), 1);
        assert!(!task(&repo, "练习11").missing_from_platform());
        let absent = task(&repo, "练习12");
        if partial {
            assert!(absent == old);
        } else {
            assert!(absent.missing_from_platform());
            assert_eq!(repo.link(&absent).unwrap(), Some(vec![1]));
        }
    }
}

#[test]
fn associated_fallback_cannot_prove_disappearance() {
    let (mut repo, sel) = seeded(false);
    let old = task(&repo, "练习12");
    let batch = run(
        |url| {
            if url.contains("member-visible") {
                return Ok(json!({"total":0,"userGroups":[]}));
            }
            if url.contains("filter=") {
                let mut v = sets(&[11]);
                v["userGroupsByProblemSetId"] = json!({"11":{"items":[
                    {"id":1,"name":"甲班","type":"LEGACY"}
                ]}});
                return Ok(v);
            }
            if url.contains("user-groups/1?") {
                return Err(DENIED);
            }
            data(url)
        },
        Some(&sel),
        &Vault,
    )
    .batch;
    let course = &batch.courses[0];
    assert!(course.issue.is_none() && !course.membership_complete);
    assert_eq!(repo.record_pta(&sel, &batch, now(), now()).unwrap(), 1);
    assert!(task(&repo, "练习12") == old);
}

#[test]
fn unverified_empty_failure_and_cancellation_preserve_tasks_and_plans() {
    let (mut repo, sel) = seeded(false);
    let tasks = repo.list().unwrap();
    let plans = repo.delivery_states().unwrap();
    let mut batch = SyncBatch {
        courses: vec![CourseBatch {
            key: sel.keys.first().unwrap().clone(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(!batch.courses[0].membership_complete);
    repo.record_pta(&sel, &batch, now(), now()).unwrap();
    batch.courses[0].membership_complete = true;
    batch.courses[0].observed = 1;
    repo.record_pta(&sel, &batch, now(), now()).unwrap();
    for failure in [
        NETWORK,
        DENIED,
        LOGIN,
        CANCEL,
        LIMIT,
        "未知结构",
        "分页上限",
    ] {
        let mut pages = 0;
        let batch = run(
            |url| {
                if url.contains("user-groups/1?") {
                    pages += 1;
                    return match failure {
                        CANCEL => Ok(sets(&[])),
                        "未知结构" => Ok(json!({"total":0})),
                        "分页上限" => {
                            let ids: Vec<_> = (1..=20).map(|i| pages * 20 + i).collect();
                            let mut v = sets(&ids);
                            v["total"] = json!(2001);
                            Ok(v)
                        }
                        _ => Err(failure),
                    };
                }
                if failure == CANCEL && pages > 0 && url.ends_with("/current") {
                    return Err(CANCEL);
                }
                data(url)
            },
            Some(&sel),
            &Vault,
        )
        .batch;
        if failure == "分页上限" {
            assert_eq!(pages, 100);
        }
        assert!(batch.issue.is_some() || !batch.courses[0].membership_complete);
        assert_eq!(repo.record_pta(&sel, &batch, now(), now()).unwrap(), 0);
        assert!(repo.list().unwrap() == tasks);
        assert_eq!(repo.delivery_states().unwrap(), plans);
    }
}

#[test]
fn retries_and_selection_limit_the_courses_compared() {
    let (mut repo, sel) = seeded(true);
    let batch = run(
        |url| {
            if url.contains("user-groups/1?") {
                return Ok(sets(&[11]));
            }
            if url.contains("user-groups/2?") {
                return Err(NETWORK);
            }
            data(url)
        },
        Some(&sel),
        &Vault,
    )
    .batch;
    repo.record_pta(&sel, &batch, now(), now()).unwrap();
    let first = task(&repo, "练习11");
    assert!(task(&repo, "练习12").missing_from_platform());
    assert!(task(&repo, "练习21").active());
    let retry = repo.pta_inbox().unwrap().retry(None).unwrap();
    let batch = run_scoped(empty, Some(&sel), Some(&retry), &Vault).batch;
    repo.record_pta(&sel, &batch, now(), now()).unwrap();
    assert!(task(&repo, "练习21").missing_from_platform());
    assert!(task(&repo, "练习11") == first);
    assert!(matches!(
        repo.record_pta(&sel, &batch, now(), now()),
        Err(StoreError::Conflict)
    ));
    let mut next = sel.clone();
    next.keys.remove(&first.course_key());
    let next = repo.select_pta(&next, now()).unwrap();
    let batch = run(empty, Some(&next), &Vault).batch;
    repo.record_pta(&next, &batch, now(), now()).unwrap();
    assert!(task(&repo, "练习11") == first);
}

#[test]
fn conflicting_rows_roll_back_the_entire_batch() {
    let (mut repo, sel) = seeded(false);
    let tasks = repo.list().unwrap();
    let plans = repo.delivery_states().unwrap();
    // The first row changes the deadline and records an event before the second fails.
    let mut batch = run(extended_deadline, Some(&sel), &Vault).batch;
    let first = task(&repo, "练习11");
    batch.courses[0].rows[1].0.source_key = first.source_key;
    assert!(matches!(
        repo.record_pta(&sel, &batch, now(), now()),
        Err(StoreError::InvalidData)
    ));
    batch.courses[0].rows[1].0.source_key = Some("pta:new".into());
    batch.courses[0].rows[1].0.id.clone_from(&first.id);
    assert!(matches!(
        repo.record_pta(&sel, &batch, now(), now()),
        Err(StoreError::Conflict)
    ));
    assert!(repo.list().unwrap() == tasks);
    assert_eq!(repo.delivery_states().unwrap(), plans);
    let events = repo.timeline(&first.id).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].revision, first.revision);
}

#[test]
fn event_insert_failure_rolls_back_tasks_events_and_reminders() {
    let (mut repo, sel) = seeded(false);
    let tasks = repo.list().unwrap();
    let plans = repo.delivery_states().unwrap();
    let first = task(&repo, "练习11");
    let mut batch = run(extended_deadline, Some(&sel), &Vault).batch;
    // Only task_events enforces revision > 0 in SQLite. Fail its insert after
    // the first row's deadline, reminders and event have already been written.
    let new = &mut batch.courses[0].rows[1].0;
    new.source_key = Some("pta:new".into());
    new.revision = 0;
    assert!(matches!(
        repo.record_pta(&sel, &batch, now(), now()),
        Err(StoreError::Database(_))
    ));
    assert!(repo.list().unwrap() == tasks);
    assert_eq!(repo.delivery_states().unwrap(), plans);
    let events = repo.timeline(&first.id).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].revision, first.revision);
}
