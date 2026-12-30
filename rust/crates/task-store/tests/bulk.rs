use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::{Connection, params};
use serde_json::json;
use study_task_domain::{DeadlineKind, Draft, Evidence, RuleError, Source, State, Task, overrides};
use study_task_store::{BulkAction, Change, Repository, StoreError, open_development_database};
use tempfile::tempdir;

fn now() -> DateTime<Utc> {
    "2026-01-01T00:00:00Z".parse().unwrap()
}

fn draft(course: &str) -> Draft {
    Draft {
        title: "练习".into(),
        platform_id: "pta".into(),
        course_name: course.into(),
        deadline_kind: DeadlineKind::Known,
        deadline_utc: Some(now() + TimeDelta::hours(1)),
        ..Default::default()
    }
}

fn platform(course: &str) -> Task {
    let mut task = Task::manual(draft(course), now()).unwrap();
    task.source = Source::Pta;
    task.source_key = Some(format!("pta:{course}"));
    task.deadline_evidence = Evidence::PlatformDate;
    task.progress_percent = Some(100.0);
    task.overrides = overrides::LINK | (1 << 24);
    task.notes = "  保留原文  ".into();
    task.metadata
        .insert("Future".into(), json!({"nested": [1, null, "值"]}));
    task
}

fn insert(db: &Connection, task: &Task) {
    db.execute(
        "INSERT INTO tasks(id,revision,source_key,payload,protected_link) VALUES(?,?,?,?,X'00FF')",
        params![
            task.id,
            task.revision,
            task.source_key,
            serde_json::to_string(task).unwrap()
        ],
    )
    .unwrap();
}

fn item(task: &Task) -> (String, i32) {
    (task.id.clone(), task.revision)
}

fn read(repo: &Repository, task: &Task) -> Task {
    repo.list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap()
}

fn assert_restored(repo: &Repository, original: &Task, at: DateTime<Utc>) {
    let mut expected = original.clone();
    expected.revision += 2;
    expected.updated_at_utc = at;
    assert!(read(repo, original) == expected);
}

#[test]
fn mixed_completion_and_undo_after_reopen() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("bulk.db");
    let mut repo = Repository::open(&path).unwrap();
    let first = repo
        .create(
            Draft {
                platform_id: "mooc".into(),
                ..draft("甲")
            },
            now(),
        )
        .unwrap();
    let other = repo.create(draft("乙"), now()).unwrap();
    let done = repo.create(draft("甲"), now()).unwrap();
    let done = repo
        .change(&done.id, 1, Change::SetState(State::Completed), now())
        .unwrap();
    let imported = platform("丙");
    insert(&open_development_database(&path).unwrap(), &imported);
    let items = [item(&first), item(&done), item(&imported)];
    let later = now() + TimeDelta::minutes(1);
    let undo = repo
        .apply_bulk(&items, BulkAction::Complete, later)
        .unwrap();
    assert_eq!(undo.len(), 2);
    drop(repo);

    let mut repo = Repository::open(&path).unwrap();
    for original in [&first, &imported] {
        let mut expected = original.clone();
        expected.state = State::Completed;
        if expected.source != Source::Manual {
            expected.overrides |= overrides::STATE;
        }
        expected.revision += 1;
        expected.updated_at_utc = later;
        assert!(read(&repo, original) == expected);
    }
    let saved = read(&repo, &imported);
    assert_eq!(repo.link(&saved).unwrap(), Some(vec![0, 255]));
    let same = repo
        .apply_bulk(&[item(&saved), item(&done)], BulkAction::Complete, later)
        .unwrap();
    assert!(same.is_empty());
    assert_eq!(repo.delivery_states().unwrap().len(), 2);
    let end = later + TimeDelta::minutes(1);
    repo.undo_bulk(&undo, end).unwrap();
    assert!(matches!(
        repo.undo_bulk(&undo, end),
        Err(StoreError::Conflict)
    ));
    drop(repo);

    let repo = Repository::open(&path).unwrap();
    assert_restored(&repo, &first, end);
    assert_restored(&repo, &imported, end);
    assert_eq!(
        repo.link(&read(&repo, &imported)).unwrap(),
        Some(vec![0, 255])
    );
    assert!(read(&repo, &done) == done);
    assert!(read(&repo, &other) == other);
    assert_eq!(repo.delivery_states().unwrap().len(), 4);
}

#[test]
fn pending_undo_restores_attention_and_respects_selection() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("attention.db");
    let db = open_development_database(&path).unwrap();
    let mut task = platform("已选");
    task.set_state(State::Completed).unwrap();
    task.observe(Some(State::Returned), "explicit", now());
    assert!(task.attention());
    insert(&db, &task);
    let mut unselected = platform("未选");
    unselected.state = State::Completed;
    insert(&db, &unselected);
    let mut manual = Task::manual(draft("未选的手动课程"), now()).unwrap();
    manual.state = State::Completed;
    insert(&db, &manual);
    let settings = json!({
        "SelectionConfirmed": true, "HideUnselectedTasks": false,
        "SelectedCourseKeys": [task.course_key()], "Revision": 4
    })
    .to_string();
    db.execute(
        "INSERT INTO settings VALUES('course-recording:pta',?)",
        [&settings],
    )
    .unwrap();
    let mut repo = Repository::open(&path).unwrap();
    let items = [item(&task), item(&unselected), item(&manual)];
    let unchanged = repo
        .apply_bulk(&items, BulkAction::Complete, now())
        .unwrap();
    assert!(unchanged.is_empty());
    assert!(read(&repo, &task) == task);
    assert!(read(&repo, &unselected) == unselected);
    let undo = repo.apply_bulk(&items, BulkAction::Pending, now()).unwrap();
    assert_eq!(undo.len(), 3);
    let pending = read(&repo, &task);
    assert_eq!(pending.state, State::Pending);
    assert_eq!(
        pending.platform_attention_acknowledged_token,
        task.platform_attention_token
    );
    assert_eq!(read(&repo, &unselected).state, State::Pending);
    assert_eq!(read(&repo, &manual).state, State::Pending);
    assert_eq!(repo.delivery_states().unwrap().len(), 2);
    repo.undo_bulk(&undo, now()).unwrap();
    assert_restored(&repo, &task, now());
    assert_restored(&repo, &unselected, now());
    assert_restored(&repo, &manual, now());
    let reminders = repo.delivery_states().unwrap();
    assert_eq!(reminders.len(), 3);
    for plan in task.plans(now()) {
        assert_eq!(reminders[&plan.id], "scheduled");
    }
    let stored: String = db
        .query_row(
            "SELECT value FROM settings WHERE key='course-recording:pta'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, settings);
}

#[test]
fn priority_round_trip_preserves_other_fields() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("priority.db");
    let mut repo = Repository::open(&path).unwrap();
    let manual = repo.create(draft("甲"), now()).unwrap();
    let mut imported = platform("乙");
    imported.title = "  原标题  ".into();
    let mut pinned = platform("丙");
    pinned.priority_override = Some(1);
    pinned.overrides |= overrides::PRIORITY;
    let db = open_development_database(&path).unwrap();
    insert(&db, &imported);
    insert(&db, &pinned);
    let undo = repo
        .apply_bulk(
            &[item(&manual), item(&imported), item(&pinned)],
            BulkAction::Priority(Some(4)),
            now(),
        )
        .unwrap();
    assert_eq!(undo.len(), 3);
    for original in [&manual, &imported, &pinned] {
        let mut expected = original.clone();
        expected.priority_override = Some(4);
        expected.revision += 1;
        if expected.source != Source::Manual {
            expected.overrides |= overrides::PRIORITY;
        }
        assert!(read(&repo, original) == expected);
        assert!(
            repo.apply_bulk(&[item(&expected)], BulkAction::Priority(Some(4)), now())
                .unwrap()
                .is_empty()
        );
    }
    repo.undo_bulk(&undo, now()).unwrap();
    for original in [&manual, &imported, &pinned] {
        assert_restored(&repo, original, now());
    }
    let before = read(&repo, &pinned);
    let clear = repo
        .apply_bulk(&[item(&before)], BulkAction::Priority(None), now())
        .unwrap();
    let automatic = read(&repo, &pinned);
    assert_eq!(automatic.priority_override, None);
    assert_eq!(automatic.overrides, pinned.overrides);
    repo.undo_bulk(&clear, now()).unwrap();
    assert_restored(&repo, &before, now());
}

#[test]
fn invalid_batches_preserve_tasks_and_reminders() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("invalid.db");
    let mut repo = Repository::open(&path).unwrap();
    let first = repo.create(draft("甲"), now()).unwrap();
    let second = repo.create(draft("乙"), now()).unwrap();
    repo.change(&second.id, 1, Change::SetState(State::Completed), now())
        .unwrap();
    let mut blocked = platform("丙");
    blocked.progress_percent = Some(99.0);
    let mut full = platform("丁");
    full.revision = i32::MAX;
    let db = open_development_database(&path).unwrap();
    insert(&db, &blocked);
    insert(&db, &full);
    let before = repo.list().unwrap();
    let reminders = repo.delivery_states().unwrap();
    for duplicate in [item(&first), (first.id.clone(), first.revision + 1)] {
        assert!(
            repo.apply_bulk(&[item(&first), duplicate], BulkAction::Complete, now())
                .is_err()
        );
    }
    for bad in [item(&second), ("missing".into(), 1)] {
        assert!(matches!(
            repo.apply_bulk(&[item(&first), bad], BulkAction::Complete, now()),
            Err(StoreError::Conflict)
        ));
    }
    for invalid in [0, 5, u8::MAX] {
        let action = BulkAction::Priority(Some(invalid));
        assert!(matches!(
            repo.apply_bulk(&[item(&first)], action, now()),
            Err(StoreError::Rule(RuleError::InvalidDraft))
        ));
        assert!(repo.apply_bulk(&[], action, now()).is_err());
    }
    assert!(matches!(
        repo.apply_bulk(&[item(&first), item(&blocked)], BulkAction::Complete, now()),
        Err(StoreError::Rule(RuleError::Progress))
    ));
    assert!(matches!(
        repo.apply_bulk(&[item(&first), item(&full)], BulkAction::Complete, now()),
        Err(StoreError::InvalidData)
    ));
    assert!(repo.list().unwrap() == before);
    assert_eq!(repo.delivery_states().unwrap(), reminders);
}

#[test]
fn history_blocks_apply_and_undo_even_at_matching_revision() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("history.db");
    let mut repo = Repository::open(&path).unwrap();
    let first = repo.create(draft("甲"), now()).unwrap();
    let second = platform("乙");
    let db = open_development_database(&path).unwrap();
    insert(&db, &second);
    let undo = repo
        .apply_bulk(&[item(&first), item(&second)], BulkAction::Complete, now())
        .unwrap();
    // Isolate the history guard from the usual revision conflict on sync.
    db.execute(
        "UPDATE tasks SET payload=json_set(payload,'$.PtaMissing',json('true')) WHERE id=?",
        [&second.id],
    )
    .unwrap();
    let history = read(&repo, &second);
    assert!(history.missing_from_platform());
    let items = [item(&read(&repo, &first)), item(&history)];
    let before = repo.list().unwrap();
    for action in [
        BulkAction::Complete,
        BulkAction::Pending,
        BulkAction::Priority(Some(1)),
        BulkAction::Priority(None),
    ] {
        assert!(matches!(
            repo.apply_bulk(&items, action, now()),
            Err(StoreError::Conflict)
        ));
    }
    assert!(matches!(
        repo.undo_bulk(&undo, now()),
        Err(StoreError::Conflict)
    ));
    assert!(repo.list().unwrap() == before);
    assert!(repo.delivery_states().unwrap().is_empty());
}

#[test]
fn external_edit_prevents_the_entire_undo() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("edit.db");
    let mut repo = Repository::open(&path).unwrap();
    let mut other = Repository::open(&path).unwrap();
    let first = repo.create(draft("甲"), now()).unwrap();
    let second = repo.create(draft("乙"), now()).unwrap();
    let items = [item(&first), item(&second)];
    let undo = repo
        .apply_bulk(&items, BulkAction::Complete, now())
        .unwrap();
    let completed = read(&other, &second);
    let mut edit = Draft::from(&completed);
    edit.notes = "来自另一窗口".into();
    let edited = other
        .change(&second.id, completed.revision, Change::Edit(edit), now())
        .unwrap();
    assert!(matches!(
        repo.undo_bulk(&undo, now()),
        Err(StoreError::Conflict)
    ));
    assert_eq!(read(&repo, &first).state, State::Completed);
    assert_eq!(read(&repo, &first).revision, 2);
    assert!(read(&repo, &second) == edited);
    assert!(repo.delivery_states().unwrap().is_empty());
    assert!(matches!(
        repo.apply_bulk(&items, BulkAction::Complete, now()),
        Err(StoreError::Conflict)
    ));
    other.delete(&second.id, edited.revision).unwrap();
    assert!(matches!(
        repo.undo_bulk(&undo, now()),
        Err(StoreError::Conflict)
    ));
    assert_eq!(read(&repo, &first).revision, 2);
}

#[test]
fn reminder_failure_rolls_back_apply_and_undo() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rollback.db");
    let mut repo = Repository::open(&path).unwrap();
    let first = repo.create(draft("甲"), now()).unwrap();
    let second = repo.create(draft("乙"), now()).unwrap();
    let undo = repo
        .apply_bulk(&[item(&first), item(&second)], BulkAction::Complete, now())
        .unwrap();
    let completed = repo.list().unwrap();
    let db = open_development_database(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_plan BEFORE INSERT ON reminders
         WHEN (SELECT count(*) FROM reminders) = 2
         BEGIN SELECT RAISE(ABORT,'test'); END;",
    )
    .unwrap();
    let items = completed.iter().map(item).collect::<Vec<_>>();
    assert!(matches!(
        repo.apply_bulk(&items, BulkAction::Pending, now()),
        Err(StoreError::Database(_))
    ));
    assert!(repo.list().unwrap() == completed);
    assert!(repo.delivery_states().unwrap().is_empty());
    assert!(matches!(
        repo.undo_bulk(&undo, now()),
        Err(StoreError::Database(_))
    ));
    assert!(repo.list().unwrap() == completed);
    assert!(repo.delivery_states().unwrap().is_empty());
    db.execute_batch("DROP TRIGGER reject_plan").unwrap();
    repo.undo_bulk(&undo, now()).unwrap();
    assert_eq!(repo.delivery_states().unwrap().len(), 4);
}

#[test]
fn undo_replans_without_resending_reminders() {
    let mut repo = Repository::open(":memory:").unwrap();
    let first = repo.create(draft("已提醒"), now()).unwrap();
    repo.set_notifications(true).unwrap();
    let claims = repo.claim(now()).unwrap();
    assert_eq!(claims.len(), 1);
    repo.settle(&claims, true, now()).unwrap();
    let second = repo.create(draft("未提醒"), now()).unwrap();
    let undo = repo
        .apply_bulk(&[item(&first), item(&second)], BulkAction::Complete, now())
        .unwrap();
    let sent = repo.delivery_states().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[&first.plans(now())[0].id], "requested");
    let later = now() + TimeDelta::hours(2);
    repo.undo_bulk(&undo, later).unwrap();
    let states = repo.delivery_states().unwrap();
    assert_eq!(states.len(), 3);
    assert_eq!(states[&first.plans(now())[0].id], "requested");
    assert!(!states.contains_key(&second.plans(now())[0].id));
    assert!(repo.claim(later).unwrap().is_empty());
    assert_eq!(repo.claim(later + TimeDelta::hours(1)).unwrap().len(), 2);
}

#[test]
fn delete_preserves_collected_tasks_links_and_reminders() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("delete.db");
    let db = open_development_database(&path).unwrap();
    let mut repo = Repository::open(&path).unwrap();
    let mut history = platform("历史");
    history.metadata.insert("PtaMissing".into(), true.into());
    assert!(history.missing_from_platform());
    let mut legacy = platform("旧版采集");
    legacy.source = Source::Mooc;
    legacy.platform_id = "mooc".into();
    legacy.source_key = None;
    let tasks = [platform("当前"), history, legacy];
    for task in &tasks {
        insert(&db, task);
        let state = if task.missing_from_platform() {
            "requested"
        } else {
            "scheduled"
        };
        db.execute(
            "INSERT INTO reminders(id,task_id,kind,due_utc,state) VALUES(?1,?1,1,10,?2)",
            params![task.id, state],
        )
        .unwrap();
    }
    let reminders = repo.delivery_states().unwrap();
    assert_eq!(reminders.len(), tasks.len());
    for task in &tasks {
        assert!(matches!(
            repo.delete(&task.id, task.revision),
            Err(StoreError::Conflict)
        ));
        assert!(read(&repo, task) == *task);
        assert_eq!(repo.link(task).unwrap(), Some(vec![0, 255]));
    }
    assert_eq!(repo.delivery_states().unwrap(), reminders);

    let manual = repo.create(draft("手动"), now()).unwrap();
    let latest = repo
        .change(
            &manual.id,
            manual.revision,
            Change::Edit(draft("手动修改后")),
            now(),
        )
        .unwrap();
    assert!(matches!(
        repo.delete(&manual.id, manual.revision),
        Err(StoreError::Conflict)
    ));
    assert!(read(&repo, &manual) == latest);
    repo.delete(&manual.id, latest.revision).unwrap();
    assert!(matches!(
        repo.delete(&manual.id, latest.revision),
        Err(StoreError::Conflict)
    ));
    assert_eq!(repo.delivery_states().unwrap(), reminders);
}

#[test]
fn visible_task_reads_latest_and_skips_unrelated_corruption() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("lookup.db");
    let mut writer = Repository::open(&path).unwrap();
    let reader = Repository::open(&path).unwrap();
    let task = writer.create(draft("甲"), now()).unwrap();
    assert!(reader.visible_task(&task.id).unwrap().as_ref() == Some(&task));
    let latest = writer
        .change(
            &task.id,
            task.revision,
            Change::SetState(State::Completed),
            now(),
        )
        .unwrap();
    let db = open_development_database(&path).unwrap();
    db.execute(
        "INSERT INTO tasks(id,revision,payload) VALUES('broken',2,'{}')",
        [],
    )
    .unwrap();
    assert!(matches!(reader.list(), Err(StoreError::InvalidData)));
    assert!(reader.visible_task(&task.id).unwrap() == Some(latest));
    assert!(reader.visible_task("missing").unwrap().is_none());
    assert!(matches!(
        reader.visible_task("broken"),
        Err(StoreError::InvalidData)
    ));
    assert!(matches!(
        writer.delete("broken", 1),
        Err(StoreError::Conflict)
    ));
    assert!(matches!(
        writer.delete("broken", 2),
        Err(StoreError::InvalidData)
    ));
}

#[test]
fn visible_task_matches_list_course_visibility() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("visibility.db");
    let db = open_development_database(&path).unwrap();
    let repo = Repository::open(&path).unwrap();
    let selected = platform("已选");
    let mut hidden = platform("未选");
    hidden.metadata.insert("PtaMissing".into(), true.into());
    insert(&db, &selected);
    insert(&db, &hidden);
    for hide in [true, false] {
        let settings = json!({
            "SelectionConfirmed": true,
            "SelectedCourseKeys": [selected.course_key()],
            "HideUnselectedTasks": hide
        });
        db.execute(
            "INSERT OR REPLACE INTO settings VALUES('course-recording:pta',?)",
            [settings.to_string()],
        )
        .unwrap();
        let list = repo.list().unwrap();
        assert_eq!(list.len(), if hide { 1 } else { 2 });
        for task in [&selected, &hidden] {
            let found = repo.visible_task(&task.id).unwrap();
            assert!(found.as_ref() == list.iter().find(|t| t.id == task.id));
        }
        assert_eq!(repo.visible_task(&hidden.id).unwrap().is_none(), hide);
    }
    db.execute(
        "UPDATE settings SET value='[]' WHERE key='course-recording:pta'",
        [],
    )
    .unwrap();
    assert!(matches!(
        repo.visible_task(&selected.id),
        Err(StoreError::InvalidData)
    ));
    assert!(repo.visible_task("missing").unwrap().is_none());
}
