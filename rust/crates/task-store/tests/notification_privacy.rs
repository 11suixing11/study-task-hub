use chrono::{DateTime, Local, TimeDelta, TimeZone, Utc};
use rusqlite::types::Value;
use study_task_domain::{DeadlineKind, Draft, Kind};
use study_task_store::{Repository, StoreError, open_development_database};
use tempfile::tempdir;

fn draft(title: &str, now: DateTime<Utc>) -> Draft {
    Draft {
        title: title.into(),
        platform_id: "pta".into(),
        deadline_kind: DeadlineKind::Known,
        deadline_utc: Some(now + TimeDelta::hours(1)),
        ..Default::default()
    }
}

#[test]
fn preferences_survive_restart_and_legacy_setters_preserve_privacy() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("preferences.db");
    let now = Local
        .with_ymd_and_hms(2026, 1, 14, 23, 30, 0)
        .single()
        .unwrap()
        .to_utc();
    let mut repo = Repository::open(&path).unwrap();
    assert!(!repo.hide_notification_titles().unwrap());
    let task = repo.create(draft("合成任务", now), now).unwrap();
    let plans = repo.delivery_states().unwrap();
    let overnight = Some((22 * 60, 7 * 60));
    repo.set_notification_preferences(overnight, true).unwrap();
    drop(repo);

    let mut poller = Repository::open(&path).unwrap();
    let mut settings = Repository::open(&path).unwrap();
    assert_eq!(poller.quiet_hours().unwrap(), overnight);
    assert!(poller.hide_notification_titles().unwrap());
    assert!(!poller.notifications().unwrap());
    settings.set_notifications(true).unwrap();
    assert!(poller.claim(now).unwrap().is_empty());
    settings.set_quiet_hours(None).unwrap();
    assert!(poller.hide_notification_titles().unwrap());
    assert_eq!(poller.delivery_states().unwrap(), plans);
    let hidden = poller.claim(now).unwrap();
    assert_eq!(hidden.len(), 1);
    assert_eq!(hidden[0].kind, Kind::DueSoon);
    assert!(hidden[0].title.is_empty());

    settings.set_notification_preferences(None, false).unwrap();
    drop(settings);
    drop(poller);
    let mut repo = Repository::open(&path).unwrap();
    assert!(repo.notifications().unwrap());
    assert_eq!(repo.quiet_hours().unwrap(), None);
    assert!(!repo.hide_notification_titles().unwrap());
    let before_expiry = now + TimeDelta::seconds(119);
    assert!(repo.claim(before_expiry).unwrap().is_empty());
    let later = now + TimeDelta::minutes(2);
    let visible = repo.claim(later).unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].title, task.title);
    repo.settle(&hidden, false, later).unwrap();
    repo.settle(&visible, true, later).unwrap();
    let after_retry = later + TimeDelta::minutes(5);
    assert!(repo.claim(after_retry).unwrap().is_empty());
    assert!(repo.list().unwrap() == [task]);
}

#[test]
fn invalid_hours_and_failed_privacy_writes_roll_back_both_preferences() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rollback.db");
    let mut repo = Repository::open(&path).unwrap();
    let original = Some((1439, 0));
    repo.set_notification_preferences(original, true).unwrap();
    for invalid in [(7, 7), (1440, 1), (0, 1440)] {
        assert!(matches!(
            repo.set_notification_preferences(Some(invalid), false),
            Err(StoreError::InvalidData)
        ));
        assert_eq!(repo.quiet_hours().unwrap(), original);
        assert!(repo.hide_notification_titles().unwrap());
    }

    let db = open_development_database(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_privacy BEFORE UPDATE ON settings
         WHEN OLD.key='preview:hide-notification-titles'
         BEGIN SELECT RAISE(ABORT,'test'); END;",
    )
    .unwrap();
    for hours in [Some((1, 60)), None] {
        assert!(matches!(
            repo.set_notification_preferences(hours, false),
            Err(StoreError::Database(_))
        ));
        assert_eq!(repo.quiet_hours().unwrap(), original);
        assert!(repo.hide_notification_titles().unwrap());
    }

    db.execute_batch(
        "DROP TRIGGER reject_privacy;
         CREATE TRIGGER ignore_quiet_removal BEFORE DELETE ON settings
         WHEN OLD.key='preview:quiet-hours'
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    assert!(matches!(
        repo.set_notification_preferences(None, false),
        Err(StoreError::Conflict)
    ));
    assert_eq!(repo.quiet_hours().unwrap(), original);
    assert!(repo.hide_notification_titles().unwrap());
}

#[test]
fn malformed_privacy_values_hide_every_claim_until_explicitly_disabled() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("corrupt.db");
    let mut repo = Repository::open(&path).unwrap();
    let db = open_development_database(&path).unwrap();
    repo.set_notifications(true).unwrap();
    let now = Utc::now();
    for raw in [
        Value::Text(String::new()),
        Value::Text("0".into()),
        Value::Text("false ".into()),
        Value::Text("false\0".into()),
        Value::Text("null".into()),
        Value::Blob(b"false".to_vec()),
        Value::Blob(vec![0xff]),
    ] {
        db.execute(
            "INSERT OR REPLACE INTO settings VALUES('preview:hide-notification-titles',?1)",
            [raw],
        )
        .unwrap();
        assert!(repo.hide_notification_titles().unwrap());
        for title in ["合成甲", "合成乙"] {
            repo.create(draft(title, now), now).unwrap();
        }
        let batch = repo.claim(now).unwrap();
        assert_eq!(batch.len(), 2);
        assert!(batch.iter().all(|claim| claim.title.is_empty()));
        repo.settle(&batch, true, now).unwrap();
    }
    repo.set_notification_preferences(None, false).unwrap();
    assert!(!repo.hide_notification_titles().unwrap());
    repo.create(draft("恢复显示", now), now).unwrap();
    assert_eq!(repo.claim(now).unwrap()[0].title, "恢复显示");
}
