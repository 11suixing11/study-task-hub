use chrono::{DateTime, Local, TimeDelta, TimeZone, Utc};
use study_task_domain::{DeadlineKind, Draft, Evidence, Kind, Source, Task};
use study_task_store::{
    CourseBatch, Repository, Selection, StoreError, SyncBatch, open_development_database,
};
use tempfile::tempdir;

fn local(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
    Local
        .with_ymd_and_hms(2026, 1, day, hour, minute, 0)
        .single()
        .unwrap()
        .to_utc()
}

fn draft(title: &str, deadline: DateTime<Utc>) -> Draft {
    Draft {
        title: title.into(),
        platform_id: "pta".into(),
        deadline_kind: DeadlineKind::Known,
        deadline_utc: Some(deadline),
        ..Default::default()
    }
}

#[test]
fn settings_survive_restart_and_switch_independently_of_notifications() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("settings.db");
    let mut repo = Repository::open(&path).unwrap();
    assert_eq!(repo.quiet_hours().unwrap(), None);
    let last_minute = Some((1439, 0));
    repo.set_quiet_hours(last_minute).unwrap();
    for bad in [(0, 0), (720, 720), (1440, 1), (1, 1440), (u16::MAX, 0)] {
        assert!(matches!(
            repo.set_quiet_hours(Some(bad)),
            Err(StoreError::InvalidData)
        ));
        assert_eq!(repo.quiet_hours().unwrap(), last_minute);
    }
    let now = local(14, 23, 59);
    let task = repo.create(draft("开关", local(15, 8, 0)), now).unwrap();
    drop(repo);

    let mut poller = Repository::open(&path).unwrap();
    let mut settings = Repository::open(&path).unwrap();
    assert_eq!(poller.quiet_hours().unwrap(), last_minute);
    assert!(!poller.notifications().unwrap());
    settings.set_notifications(true).unwrap();
    assert!(poller.claim(now).unwrap().is_empty());
    settings.set_quiet_hours(Some((0, 1439))).unwrap();
    assert!(poller.notifications().unwrap());
    let midnight = local(15, 0, 0);
    assert!(poller.claim(midnight).unwrap().is_empty());
    settings.set_notifications(false).unwrap();
    assert_eq!(poller.quiet_hours().unwrap(), Some((0, 1439)));
    settings.set_quiet_hours(None).unwrap();
    assert!(poller.claim(midnight).unwrap().is_empty());
    settings.set_notifications(true).unwrap();
    assert_eq!(poller.claim(midnight).unwrap().len(), 1);
    assert!(poller.list().unwrap() == [task]);
    let reopened = Repository::open(&path).unwrap();
    assert_eq!(reopened.quiet_hours().unwrap(), None);
}

#[test]
fn daytime_queues_sync_reminders_and_claims_one_batch_at_the_exclusive_end() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("day.db");
    let mut repo = Repository::open(&path).unwrap();
    let start = local(14, 12, 15);
    let end = local(14, 13, 45);
    let before = start - TimeDelta::milliseconds(1);
    repo.set_notifications(true).unwrap();
    repo.set_quiet_hours(Some((12 * 60 + 15, 13 * 60 + 45)))
        .unwrap();
    repo.create(draft("静音前", end), before).unwrap();
    let first = repo.claim(before).unwrap();
    assert_eq!(first.len(), 1);
    repo.settle(&first, true, before).unwrap();

    // Sync must still enqueue both the new task and its normal deadline plans.
    let mut task = Task::manual(draft("静音期间新增", end), start).unwrap();
    task.source = Source::Pta;
    task.source_key = Some("test-set".into());
    task.deadline_evidence = Evidence::PlatformDate;
    let key = task.course_key();
    let selection = repo
        .select_pta(
            &Selection {
                keys: [key.clone()].into(),
                ..Default::default()
            },
            start,
        )
        .unwrap();
    let batch = SyncBatch {
        courses: vec![CourseBatch {
            key,
            rows: vec![(task, vec![1])],
            observed: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    let saved = repo.record_pta(&selection, &batch, start, start).unwrap();
    assert_eq!(saved, 1);
    for at in [start, local(14, 13, 0), end - TimeDelta::milliseconds(1)] {
        assert!(repo.claim(at).unwrap().is_empty());
    }
    let db = open_development_database(&path).unwrap();
    let untouched: i64 = db
        .query_row(
            "SELECT count(*) FROM reminders WHERE due_utc<=?1 AND state='scheduled'
             AND attempts=0 AND requested_utc IS NULL AND lease_until_utc IS NULL
             AND next_attempt_utc IS NULL AND error_code IS NULL",
            [end.timestamp_millis()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(untouched, 2);
    // The domain still allows DueSoon at the exact deadline.
    let batch = repo.claim(end).unwrap();
    assert_eq!(batch.len(), 2);
    assert_eq!(batch[0].kind, Kind::DueSoon);
    assert_eq!(batch[1].kind, Kind::NewTask);
    repo.settle(&batch, true, end).unwrap();
    assert!(repo.claim(end + TimeDelta::minutes(3)).unwrap().is_empty());
}

#[test]
fn overnight_drops_expired_due_soon_and_preserves_the_two_hour_overdue_plan() {
    let mut repo = Repository::open(":memory:").unwrap();
    let start = local(14, 22, 30);
    let end = local(15, 7, 15);
    repo.set_notifications(true).unwrap();
    repo.set_quiet_hours(Some((22 * 60 + 30, 7 * 60 + 15)))
        .unwrap();
    let early = local(15, 4, 0);
    repo.create(draft("凌晨截止", early), start).unwrap();
    let deadline = end - TimeDelta::milliseconds(1);
    repo.create(draft("刚过截止", deadline), start).unwrap();
    for at in [start, local(14, 23, 59), local(15, 0, 0), deadline] {
        assert!(repo.claim(at).unwrap().is_empty());
    }
    assert_eq!(repo.delivery_states().unwrap().len(), 4);
    let ready = repo.claim(end).unwrap();
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].kind, Kind::Overdue);
    assert_eq!(ready[0].title, "凌晨截止");
    repo.settle(&ready, true, end).unwrap();
    assert_eq!(repo.delivery_states().unwrap().len(), 2);
    let due = deadline + TimeDelta::hours(2);
    let just_before = due - TimeDelta::milliseconds(1);
    assert!(repo.claim(just_before).unwrap().is_empty());
    let later = repo.claim(due).unwrap();
    assert_eq!(later.len(), 1);
    assert_eq!(later[0].kind, Kind::Overdue);
    assert_eq!(later[0].title, "刚过截止");
}

#[test]
fn quiet_polls_preserve_the_retry_budget_and_backoff() {
    let mut repo = Repository::open(":memory:").unwrap();
    let now = local(14, 8, 59);
    let end = local(14, 10, 0);
    repo.create(draft("重试", local(14, 11, 0)), now).unwrap();
    repo.set_notifications(true).unwrap();
    repo.set_quiet_hours(Some((9 * 60, 10 * 60))).unwrap();
    let initial = repo.claim(now).unwrap();
    assert_eq!(initial.len(), 1);
    repo.settle(&initial, false, now).unwrap();
    for minute in [0, 1, 6, 59] {
        assert!(repo.claim(local(14, 9, minute)).unwrap().is_empty());
    }
    let retry = repo.claim(end).unwrap();
    assert_eq!(retry.len(), 1);
    repo.settle(&retry, false, end).unwrap();
    assert!(repo.claim(local(14, 10, 4)).unwrap().is_empty());
    assert_eq!(repo.claim(local(14, 10, 5)).unwrap().len(), 1);
}

#[test]
fn corrupt_settings_block_delivery_until_replaced_or_removed() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("corrupt.db");
    let mut repo = Repository::open(&path).unwrap();
    let db = open_development_database(&path).unwrap();
    let now = local(14, 12, 0);
    repo.create(draft("待领取", local(14, 14, 0)), now).unwrap();
    repo.set_notifications(true).unwrap();
    for raw in ["?", "null", "[]", "[1,2,3]", "[-1,0]", "[1,1440]", "[7,7]"] {
        db.execute(
            "INSERT OR REPLACE INTO settings VALUES('preview:quiet-hours',?1)",
            [raw],
        )
        .unwrap();
        assert!(matches!(repo.quiet_hours(), Err(StoreError::InvalidData)));
        assert!(matches!(repo.claim(now), Err(StoreError::InvalidData)));
    }
    repo.set_quiet_hours(Some((0, 1439))).unwrap();
    assert!(repo.claim(now).unwrap().is_empty());
    db.execute(
        "UPDATE settings SET value=x'FF' WHERE key='preview:quiet-hours'",
        [],
    )
    .unwrap();
    assert!(matches!(repo.claim(now), Err(StoreError::InvalidData)));
    repo.set_notifications(false).unwrap();
    assert!(repo.claim(now).unwrap().is_empty());
    repo.set_quiet_hours(None).unwrap();
    assert_eq!(repo.quiet_hours().unwrap(), None);
    repo.set_notifications(true).unwrap();
    assert_eq!(repo.claim(now).unwrap().len(), 1);
}
