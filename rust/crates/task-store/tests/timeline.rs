use chrono::{DateTime, Local, TimeDelta, Utc};
use rusqlite::{Connection, params};
use serde_json::json;
use study_task_domain::{DeadlineKind, Draft, Evidence, Source, State, Task};
use study_task_store::{
    BulkAction, Change, CourseBatch, EventOrigin, LinkEdit, Repository, Selection, StoreError,
    SyncBatch, TaskEvent,
};
use tempfile::tempdir;

fn minute(n: i64) -> DateTime<Utc> {
    let base: DateTime<Utc> = "2026-01-01T00:00:00.123456789Z".parse().unwrap();
    base + TimeDelta::minutes(n)
}

fn draft() -> Draft {
    Draft {
        title: "PRIVATE-title".into(),
        platform_id: "pta".into(),
        course_name: "PRIVATE-course".into(),
        deadline_kind: DeadlineKind::Known,
        deadline_utc: Some(minute(120)),
        progress_percent: Some(100.0),
        score_text: "PRIVATE-score".into(),
        notes: "PRIVATE-notes".into(),
        ..Default::default()
    }
}

fn local(at: DateTime<Utc>) -> String {
    let time = at.with_timezone(&Local);
    format!("{} UTC{}", time.naive_local(), time.offset())
}

fn stored_count(db: &Connection, id: &str) -> i64 {
    db.query_row(
        "SELECT count(*) FROM task_events WHERE task_id=?",
        [id],
        |r| r.get(0),
    )
    .unwrap()
}

fn assert_private(db: &Connection, events: &[TaskEvent]) {
    assert!(events.iter().all(|e| !e.summary.contains("PRIVATE")));
    let mut stmt = db.prepare("SELECT event FROM task_events").unwrap();
    let mut rows = stmt.query([]).unwrap();
    let mut count = 0;
    while let Some(row) = rows.next().unwrap() {
        let event: String = row.get(0).unwrap();
        assert!(!event.contains("PRIVATE"));
        count += 1;
    }
    assert_eq!(count, events.len());
}

#[test]
fn manual_history_preserves_instants_and_only_names_private_fields_after_reopen() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("manual.db");
    let mut repo = Repository::open(&path).unwrap();
    let task = repo
        .create_with_link(draft(), Some(b"PRIVATE-link".to_vec()), minute(0))
        .unwrap();
    let id = &task.id;
    let edited = Draft {
        title: "PRIVATE-new-title".into(),
        course_name: "PRIVATE-new-course".into(),
        notes: "PRIVATE-new-notes".into(),
        score_text: "PRIVATE-new-score".into(),
        progress_percent: Some(25.0),
        priority_override: Some(2),
        deadline_utc: Some(minute(180)),
        ..draft()
    };
    let changed = repo
        .change_with_link(
            id,
            task.revision,
            Change::Edit(edited),
            LinkEdit::Replace(b"PRIVATE-new-link".to_vec()),
            minute(1),
        )
        .unwrap();
    let edit = Change::Edit(Draft::from(&changed));
    let same = repo.change(id, changed.revision, edit, minute(2)).unwrap();
    let done = repo
        .change(
            id,
            same.revision,
            Change::SetState(State::Completed),
            minute(3),
        )
        .unwrap();
    drop(repo);

    let repo = Repository::open(&path).unwrap();
    let events = repo.timeline(id).unwrap();
    assert_eq!(events.len(), 3);
    for (event, saved) in events.iter().zip([&done, &changed, &task]) {
        assert_eq!(event.origin, EventOrigin::Manual);
        assert_eq!(event.revision, saved.revision);
        assert_eq!(event.at, saved.updated_at_utc);
    }
    assert!(events[0].summary.contains("待办 → 已完成"));
    let edit = &events[1].summary;
    for field in ["标题", "课程", "备注", "进度", "成绩", "优先级", "截止"] {
        assert!(edit.contains(field), "{field}");
    }
    let (before, after) = edit.split_once('→').unwrap();
    assert!(before.contains(&local(minute(120))));
    assert!(after.contains(&local(minute(180))));
    assert!(events[2].summary.contains("新增任务"));
    assert_private(&Connection::open(path).unwrap(), &events);
}

#[test]
fn existing_v1_starts_empty_and_an_inverted_old_date_is_not_trusted() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("v1.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("../src/schema.sql")).unwrap();
    db.execute_batch("PRAGMA application_id=0x53544852; PRAGMA user_version=1;")
        .unwrap();
    let mut old = Task::manual(draft(), minute(0)).unwrap();
    old.revision = 7;
    old.begin_utc = Some(minute(121));
    db.execute(
        "INSERT INTO tasks(id,revision,payload) VALUES(?,?,?)",
        params![old.id, old.revision, serde_json::to_string(&old).unwrap()],
    )
    .unwrap();
    let mut repo = Repository::open(&path).unwrap();
    assert!(repo.timeline(&old.id).unwrap().is_empty());
    assert_eq!(stored_count(&db, &old.id), 0);
    repo.change(&old.id, 7, Change::Edit(draft()), minute(1))
        .unwrap();
    drop(repo);
    let events = Repository::open(&path).unwrap().timeline(&old.id).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].revision, 8);
    let (before, after) = events[0].summary.split_once('→').unwrap();
    assert!(before.contains("待核对") && !before.contains("可信"));
    assert!(before.contains(&local(minute(120))));
    assert!(after.contains("手动确认") && after.contains(&local(minute(120))));
}

#[test]
fn failed_batch_rolls_back_and_successful_batch_and_undo_are_distinct() {
    let mut repo = Repository::open(":memory:").unwrap();
    let task = repo.create(draft(), minute(0)).unwrap();
    let item = (task.id.clone(), task.revision);
    let original = repo.timeline(&task.id).unwrap();
    let invalid = [item.clone(), ("absent".into(), 1)];
    assert!(matches!(
        repo.apply_bulk(&invalid, BulkAction::Complete, minute(1)),
        Err(StoreError::Conflict)
    ));
    assert_eq!(repo.timeline(&task.id).unwrap(), original);
    assert_eq!(repo.visible_task(&task.id).unwrap().unwrap().revision, 1);
    let undo = repo
        .apply_bulk(&[item], BulkAction::Complete, minute(2))
        .unwrap();
    repo.undo_bulk(&undo, minute(2)).unwrap();
    let events = repo.timeline(&task.id).unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].origin, EventOrigin::Undo);
    assert!(events[0].summary.contains("已完成 → 待办"));
    assert_eq!(events[1].origin, EventOrigin::Batch);
    assert!(events[1].summary.contains("待办 → 已完成"));
    assert_eq!(events[2], original[0]);
}

#[test]
fn limit_counts_events_per_task_even_with_gaps_and_identical_timestamps() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("limit.db");
    let mut repo = Repository::open(&path).unwrap();
    let db = Connection::open(&path).unwrap();
    let other = repo.create(draft(), minute(0)).unwrap();
    let mut task = repo.create(draft(), minute(0)).unwrap();
    let mut revisions = Vec::new();
    for i in 0..55 {
        let next = if i % 2 == 0 {
            State::Ignored
        } else {
            State::Pending
        };
        task = repo
            .change(&task.id, task.revision, Change::SetState(next), minute(1))
            .unwrap();
        revisions.push(task.revision);
        task = repo
            .change(&task.id, task.revision, Change::SetState(next), minute(1))
            .unwrap();
    }
    let events = repo.timeline(&task.id).unwrap();
    assert_eq!(stored_count(&db, &task.id), 50);
    assert_eq!(
        events.iter().map(|e| e.revision).collect::<Vec<_>>(),
        revisions.into_iter().rev().take(50).collect::<Vec<_>>()
    );
    repo.delete(&task.id, task.revision).unwrap();
    assert!(repo.timeline(&task.id).unwrap().is_empty());
    assert_eq!(stored_count(&db, &task.id), 0);
    assert_eq!(repo.timeline(&other.id).unwrap().len(), 1);
}

#[test]
fn event_write_failure_aborts_the_edit_and_unrecognized_data_is_never_displayed() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("failure.db");
    let mut repo = Repository::open(&path).unwrap();
    let task = repo.create(draft(), minute(0)).unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_event BEFORE INSERT ON task_events
         BEGIN SELECT RAISE(ABORT,'test'); END;",
    )
    .unwrap();
    let change = Change::SetState(State::Completed);
    assert!(matches!(
        repo.change(&task.id, task.revision, change, minute(1)),
        Err(StoreError::Database(_))
    ));
    assert!(repo.visible_task(&task.id).unwrap().unwrap() == task);
    assert_eq!(repo.timeline(&task.id).unwrap().len(), 1);
    db.execute(
        "UPDATE task_events SET event=json_set(event,'$.changes[0]',?)",
        ["PRIVATE-injected"],
    )
    .unwrap();
    assert!(matches!(
        repo.timeline(&task.id),
        Err(StoreError::InvalidData)
    ));
    for malformed in [
        json!({"at": minute(0), "origin": "Sync", "changes": ["Title"], "summary": "PRIVATE"}),
        json!({"at": minute(0), "origin": "PRIVATE", "changes": ["Title"]}),
        json!({"at": minute(0), "origin": "Sync", "changes": []}),
        json!({"at": minute(0), "origin": "Sync", "changes": vec!["Title"; 256]}),
    ] {
        db.execute("UPDATE task_events SET event=?", [malformed.to_string()])
            .unwrap();
        assert!(matches!(
            repo.timeline(&task.id),
            Err(StoreError::InvalidData)
        ));
    }
}

fn sync(repo: &mut Repository, sel: &Selection, incoming: Option<&Task>, n: i64) {
    let rows: Vec<_> = incoming
        .into_iter()
        .map(|task| (task.clone(), b"PRIVATE-link".to_vec()))
        .collect();
    let count = rows.len();
    let batch = SyncBatch {
        courses: vec![CourseBatch {
            key: sel.keys.first().unwrap().clone(),
            name: "PRIVATE-class".into(),
            observed: count,
            membership_complete: true,
            rows,
            ..Default::default()
        }],
        ..Default::default()
    };
    let saved = repo
        .record_pta(sel, &batch, minute(n - 1), minute(n))
        .unwrap();
    assert_eq!(saved, count);
}

fn import_pta(repo: &mut Repository) -> (Selection, Task) {
    let mut task = Task::manual(draft(), minute(0)).unwrap();
    task.source = Source::Pta;
    task.source_key = Some("pta:PRIVATE-source".into());
    task.recording_course_key = format!("pta:{}", "A".repeat(64));
    task.deadline_evidence = Evidence::PlatformDate;
    task.observe(Some(State::Pending), "explicit", minute(0));
    for key in [
        "PlatformStatusText",
        "DisplayedTimeText",
        "Account",
        "PlatformTitle",
    ] {
        task.metadata.insert(key.into(), json!("PRIVATE-raw"));
    }
    task.metadata
        .insert("CollectedAtUtc".into(), json!(minute(0)));
    let mut sel = repo.selection().unwrap();
    sel.keys.insert(task.course_key());
    let sel = repo.select_pta(&sel, minute(0)).unwrap();
    sync(repo, &sel, Some(&task), 1);
    (sel, task)
}

#[test]
fn sync_ignores_collection_times_but_tracks_history_and_recovery_once() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("sync.db");
    let mut repo = Repository::open(&path).unwrap();
    let (sel, mut task) = import_pta(&mut repo);
    let first = repo.timeline(&task.id).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].at, task.updated_at_utc);
    task.updated_at_utc = minute(2);
    task.platform_state_observed_at_utc = Some(minute(2));
    task.metadata
        .insert("CollectedAtUtc".into(), json!(minute(2)));
    sync(&mut repo, &sel, Some(&task), 2);
    assert_eq!(repo.visible_task(&task.id).unwrap().unwrap().revision, 2);
    assert_eq!(repo.timeline(&task.id).unwrap(), first);
    sync(&mut repo, &sel, None, 3);
    sync(&mut repo, &sel, None, 4);
    sync(&mut repo, &sel, Some(&task), 5);
    let events = repo.timeline(&task.id).unwrap();
    assert_eq!(events.len(), 3);
    assert!(events.iter().all(|e| e.origin == EventOrigin::Sync));
    assert_eq!(events[0].at, minute(5));
    assert!(events[0].summary.contains("恢复"));
    assert_eq!(events[1].at, minute(3));
    assert!(events[1].summary.contains("移入历史"));
    assert_eq!(events[2], first[0]);
    assert_private(&Connection::open(path).unwrap(), &events);
}

#[test]
fn same_instant_can_change_evidence_be_retired_and_then_manually_confirmed() {
    let mut repo = Repository::open(":memory:").unwrap();
    let (sel, mut task) = import_pta(&mut repo);
    task.deadline_evidence = Evidence::InferredYear;
    sync(&mut repo, &sel, Some(&task), 2);
    task.deadline_evidence = Evidence::RemainingTime;
    sync(&mut repo, &sel, Some(&task), 3);
    task.deadline_kind = DeadlineKind::Unknown;
    task.deadline_utc = None;
    task.deadline_evidence = Evidence::Unknown;
    task.metadata
        .insert("NeedsVerification".into(), json!(true));
    sync(&mut repo, &sel, Some(&task), 4);
    let retained = repo.visible_task(&task.id).unwrap().unwrap();
    assert_eq!(retained.deadline_utc, Some(minute(120)));
    assert!(retained.trusted_deadline().is_none());
    let confirm = Draft {
        confirm_deadline: true,
        ..Draft::from(&retained)
    };
    repo.change(
        &task.id,
        retained.revision,
        Change::Edit(confirm),
        minute(5),
    )
    .unwrap();
    let events = repo.timeline(&task.id).unwrap();
    assert_eq!(events.len(), 5);
    assert_eq!(events[0].origin, EventOrigin::Manual);
    let (before, after) = events[0].summary.split_once('→').unwrap();
    assert!(before.contains("待核对") && !before.contains("可信"));
    assert!(after.contains("手动确认") && after.contains("可信"));
    assert!(events[1].summary.contains("标为待核对"));
    assert!(events[2].summary.contains("剩余时间估算"));
    assert!(events[3].summary.contains("年份推定"));
    assert!(events[4].summary.contains("平台明确"));
}

#[test]
fn review_alone_is_meaningful_and_unknown_is_distinct_from_no_deadline() {
    let mut repo = Repository::open(":memory:").unwrap();
    let (sel, mut task) = import_pta(&mut repo);
    task.metadata
        .insert("NeedsVerification".into(), json!(true));
    sync(&mut repo, &sel, Some(&task), 2);
    task.metadata
        .insert("NeedsVerification".into(), json!(false));
    sync(&mut repo, &sel, Some(&task), 3);
    task.deadline_kind = DeadlineKind::None;
    task.deadline_utc = None;
    task.deadline_evidence = Evidence::Unknown;
    sync(&mut repo, &sel, Some(&task), 4);
    task.deadline_kind = DeadlineKind::Unknown;
    sync(&mut repo, &sel, Some(&task), 5);
    let events = repo.timeline(&task.id).unwrap();
    assert_eq!(events.len(), 5);
    assert!(events[0].summary.contains("无截止时间 → 时间未知"));
    assert!(events[1].summary.contains("→ 无截止时间"));
    assert_eq!(events[2].summary, "解除待核对");
    assert_eq!(events[3].summary, "标为待核对");
}

#[test]
fn manual_state_can_mask_an_official_change_and_acknowledgement_stays_private() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ack.db");
    let mut repo = Repository::open(&path).unwrap();
    let (_, task) = import_pta(&mut repo);
    let id = &task.id;
    repo.change(id, 1, Change::SetState(State::Completed), minute(2))
        .unwrap();
    let observation = Change::Observation {
        state: Some(State::Returned),
        evidence: "PRIVATE-evidence".into(),
    };
    let observed = repo.change(id, 2, observation, minute(3)).unwrap();
    assert!(observed.attention());
    assert_eq!(observed.state, State::Completed);
    repo.change(id, 3, Change::Acknowledge, minute(4)).unwrap();
    repo.change(id, 4, Change::Acknowledge, minute(5)).unwrap();
    let events = repo.timeline(id).unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(events[0].at, minute(4));
    assert!(events[0].summary.contains("已确认官网变化"));
    assert_eq!(events[1].origin, EventOrigin::Sync);
    assert!(events[1].summary.contains("官网状态 待办 → 被打回"));
    let db = Connection::open(path).unwrap();
    assert_private(&db, &events);
    let token = &observed.platform_attention_token;
    assert!(events.iter().all(|e| !e.summary.contains(token)));
    let leaked: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM task_events WHERE instr(event,?))",
            [token],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!leaked);
}
