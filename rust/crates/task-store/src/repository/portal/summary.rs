use super::super::{Repository, StoreError};
use chrono::{DateTime, Local};
use rusqlite::{Connection, OptionalExtension};

#[derive(serde::Deserialize)]
struct Coverage {
    revision: i64,
    selected: usize,
    read: usize,
}

impl Repository {
    pub fn portal_summary(&self, id: &str) -> Result<Option<String>, StoreError> {
        super::portal_source(id).ok_or(StoreError::InvalidData)?;
        summary(&self.0, id).map_err(|_| StoreError::InvalidData)
    }
}

fn summary(db: &Connection, id: &str) -> Result<Option<String>, StoreError> {
    let tx = db.unchecked_transaction()?;
    // Use commit order, as in the PTA inbox. The system clock can move backwards.
    let latest: Option<(String, i64, String, String)> = tx
        .query_row(
            "SELECT id, finished_utc, result, coverage FROM sync_runs
             WHERE platform_id=?1 AND finished_utc IS NOT NULL
             ORDER BY rowid DESC LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((run, millis, result, coverage)) = latest else {
        return Ok(None);
    };
    let finished = DateTime::from_timestamp_millis(millis).ok_or(StoreError::InvalidData)?;
    let time = finished.with_timezone(&Local).format("%m-%d %H:%M");
    let coverage: Coverage =
        serde_json::from_str(&coverage).map_err(|_| StoreError::InvalidData)?;
    if coverage.revision < 0 || coverage.selected == 0 {
        return Err(StoreError::InvalidData);
    }
    let selection = super::selection::load(&tx, id)?;
    if coverage.revision != selection.revision {
        return Ok(Some(format!("{time} · 选择已变更\n请按当前选择重新同步")));
    }

    let mut stmt = tx.prepare(
        "SELECT course_key, result, observed_count, saved_count, error_code IS NULL
         FROM sync_course_results WHERE sync_run_id=?1",
    )?;
    let mut rows = stmt.query([run])?;
    let (mut success, mut failed, mut review, mut saved) = (0, 0, 0, 0_usize);
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        let observed = row.get::<_, u32>(2)? as usize;
        let count = row.get::<_, u32>(3)? as usize;
        if !selection.keys.contains(&key) {
            return Err(StoreError::InvalidData);
        }
        match row.get::<_, String>(1)?.as_str() {
            "ok" if count == observed && row.get::<_, bool>(4)? => success += 1,
            "review" if count == observed => review += 1,
            "failed" if count == 0 => failed += 1,
            _ => return Err(StoreError::InvalidData),
        }
        saved = saved.checked_add(count).ok_or(StoreError::InvalidData)?;
    }

    let reported = success + failed + review;
    if coverage.selected != selection.keys.len() || coverage.read != reported {
        return Err(StoreError::InvalidData);
    }
    // A global failure records the run without any per-course results.
    if result == "failed" && reported == 0 {
        failed = coverage.selected;
    } else if reported != coverage.selected {
        return Err(StoreError::InvalidData);
    }
    let status = match result.as_str() {
        "failed" if failed == coverage.selected => "同步失败",
        "partial" if failed > 0 && failed < reported => "部分失败",
        "partial" if failed == 0 && review > 0 => "同步待核实",
        "ok" if success == reported && saved == 0 => "暂无任务",
        "ok" if success == reported => "同步完成",
        _ => return Err(StoreError::InvalidData),
    };
    Ok(Some(format!(
        "{time} · {status} · 保存 {saved} 项\n成功 {success} 门 · 失败 {failed} 门 · 待核实 {review} 门"
    )))
}

#[cfg(test)]
mod tests {
    use crate::{CourseBatch, Repository, Selection, StoreError, SyncBatch};
    use chrono::{Local, Utc};
    use rusqlite::params;

    fn select(repo: &mut Repository, id: &str, keys: &str) -> Selection {
        let mut sel = repo.portal_selection(id).unwrap();
        sel.keys = keys.chars().map(|c| c.to_string().repeat(64)).collect();
        let names = sel
            .keys
            .iter()
            .map(|key| (key.clone(), "样例课程".to_owned()))
            .collect();
        repo.select_portal(id, &sel, &names, Utc::now()).unwrap()
    }

    fn single_course(issue: Option<&'static str>) -> SyncBatch {
        SyncBatch {
            courses: vec![CourseBatch {
                key: "a".repeat(64),
                name: "样例课程".into(),
                membership_complete: issue.is_none(),
                issue,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn distinguishes_first_read_empty_failure_and_changed_selection() {
        let mut repo = Repository::open(":memory:").unwrap();
        let sel = select(&mut repo, "mooc", "a");
        assert_eq!(repo.portal_summary("mooc").unwrap(), None);
        let now = Utc::now();
        repo.record_portal("mooc", &sel, &single_course(None), now, now)
            .unwrap();
        let time = now.with_timezone(&Local).format("%m-%d %H:%M");
        assert_eq!(
            repo.portal_summary("mooc").unwrap().unwrap(),
            format!("{time} · 暂无任务 · 保存 0 项\n成功 1 门 · 失败 0 门 · 待核实 0 门")
        );

        repo.0
            .execute_batch(
                "INSERT INTO sync_runs
                 SELECT 'failed',platform_id,0,1,'failed',json_set(coverage,'$.read',0),'样例错误'
                 FROM sync_runs;
                 INSERT INTO sync_runs VALUES('running','mooc',2,NULL,'pending','{}',NULL);",
            )
            .unwrap();
        let failed = repo.portal_summary("mooc").unwrap().unwrap();
        assert!(failed.ends_with("同步失败 · 保存 0 项\n成功 0 门 · 失败 1 门 · 待核实 0 门"));
        select(&mut repo, "mooc", "b");
        let stale = repo.portal_summary("mooc").unwrap().unwrap();
        assert!(stale.ends_with("选择已变更\n请按当前选择重新同步"));
    }

    #[test]
    fn distinguishes_review_from_failed_course_with_no_saved_rows() {
        let mut repo = Repository::open(":memory:").unwrap();
        let sel = select(&mut repo, "mooc", "a");
        let now = Utc::now();
        for (issue, status) in [(crate::REVIEW, "同步待核实"), ("样例错误", "同步失败")]
        {
            let batch = single_course(Some(issue));
            repo.record_portal("mooc", &sel, &batch, now, now).unwrap();
            let summary = repo.portal_summary("mooc").unwrap().unwrap();
            assert!(summary.contains(status));
            assert!(!summary.contains(issue));
        }
    }

    #[test]
    fn counts_only_the_requested_platform_even_for_a_shared_source() {
        let mut repo = Repository::open(":memory:").unwrap();
        let sel = select(&mut repo, "yuketang", "abc");
        let other = select(&mut repo, "changjiang", "a");
        repo.0
            .execute(
                "INSERT INTO sync_runs VALUES
                 ('one','yuketang',0,1,'partial',
                  json_object('revision',?1,'selected',3,'read',3),'样例错误'),
                 ('two','changjiang',0,2,'ok',
                  json_object('revision',?2,'selected',1,'read',1),NULL)",
                params![sel.revision, other.revision],
            )
            .unwrap();
        repo.0
            .execute(
                "INSERT INTO sync_course_results VALUES
                 ('one',?1,'ok',2,2,NULL), ('one',?2,'failed',9,0,'样例错误'),
                 ('one',?3,'review',3,3,'样例提示'), ('two',?1,'ok',7,7,NULL)",
                params!["a".repeat(64), "b".repeat(64), "c".repeat(64)],
            )
            .unwrap();
        let first = repo.portal_summary("yuketang").unwrap().unwrap();
        let second = repo.portal_summary("changjiang").unwrap().unwrap();
        assert!(first.ends_with("部分失败 · 保存 5 项\n成功 1 门 · 失败 1 门 · 待核实 1 门"));
        assert!(second.ends_with("同步完成 · 保存 7 项\n成功 1 门 · 失败 0 门 · 待核实 0 门"));
        assert!(!first.contains("样例"));
    }

    #[test]
    fn rejects_corrupt_history_instead_of_reporting_no_tasks() {
        let mut repo = Repository::open(":memory:").unwrap();
        let sel = select(&mut repo, "ucampus", "a");
        repo.0
            .execute(
                "INSERT INTO sync_runs VALUES
                 ('bad','ucampus',0,1,'ok',json_object('revision',?1,'selected',1,'read',1),NULL)",
                [sel.revision],
            )
            .unwrap();
        let invalid = || {
            assert!(matches!(
                repo.portal_summary("ucampus"),
                Err(StoreError::InvalidData)
            ));
        };
        invalid();
        repo.0
            .execute(
                "INSERT INTO sync_course_results VALUES('bad',?1,'ok',0,-1,NULL)",
                ["a".repeat(64)],
            )
            .unwrap();
        invalid();
        repo.0
            .execute_batch(
                "UPDATE sync_course_results SET saved_count=0;
                 UPDATE sync_runs SET coverage='样例异常数据';",
            )
            .unwrap();
        invalid();
        assert!(repo.portal_summary("other").is_err());
    }
}
