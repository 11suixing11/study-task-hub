use chrono::{TimeDelta, Utc};
use study_task_domain::*;
use study_task_store::*;
use tempfile::tempdir;
fn draft() -> Draft {
    Draft {
        title: "同名".into(),
        platform_id: "pta".into(),
        deadline_kind: DeadlineKind::Known,
        deadline_utc: Some(Utc::now() + TimeDelta::hours(1)),
        ..Default::default()
    }
}
#[test]
fn restart_conflicts_and_requested_history() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("dev.db");
    let now = Utc::now();
    let mut repo = Repository::open(&path).unwrap();
    let first = repo.create(draft(), now).unwrap();
    drop(repo);
    let db = open_development_database(&path).unwrap();
    let count = || {
        db.query_row("SELECT count(*) FROM reminders", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(count(), 2);
    db.execute_batch("UPDATE reminders SET state='requested',requested_utc=10 WHERE kind=1")
        .unwrap();
    let mut repo = Repository::open(&path).unwrap();
    assert_eq!(repo.list().unwrap()[0].id, first.id);
    let mut other = Repository::open(&path).unwrap();
    repo.change(&first.id, 1, Change::SetState(State::Completed), now)
        .unwrap();
    assert_eq!(count(), 1);
    assert!(matches!(
        other.change(&first.id, 1, Change::SetState(State::Ignored), now),
        Err(StoreError::Conflict)
    ));
    assert!(matches!(
        other.delete(&first.id, 1),
        Err(StoreError::Conflict)
    ));
    other
        .change(&first.id, 2, Change::SetState(State::Pending), now)
        .unwrap();
    assert_eq!(count(), 2);
    assert_eq!(
        db.query_row(
            "SELECT requested_utc FROM reminders WHERE kind=1",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        10
    );
    repo.delete(&first.id, 3).unwrap();
    assert_eq!(count(), 0);
}
#[test]
fn selected_course_and_reminders_commit_together() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("dev.db");
    let now = Utc::now();
    let db = open_development_database(&path).unwrap();
    db.execute_batch(r#"INSERT INTO settings VALUES('course-recording:pta','{"SelectionConfirmed":true,"SelectedCourseKeys":[],"Revision":5,"Future":7}');
    CREATE TRIGGER reject_plan BEFORE INSERT ON reminders BEGIN SELECT RAISE(ABORT,'test'); END;"#).unwrap();
    let mut repo = Repository::open(&path).unwrap();
    assert!(repo.create(draft(), now).is_err());
    assert_eq!(
        db.query_row("SELECT count(*) FROM tasks", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    db.execute_batch("DROP TRIGGER reject_plan").unwrap();
    repo.create(draft(), now).unwrap();
    repo.create(draft(), now).unwrap();
    assert_eq!(repo.list().unwrap().len(), 2);
    assert!(db.query_row("SELECT json_extract(value,'$.Revision')=6 AND json_extract(value,'$.Future')=7 FROM settings",[],|r|r.get::<_,bool>(0)).unwrap());
}
#[test]
fn lease_recovery_and_late_receipt() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("lease.db");
    let now = Utc::now();
    let mut a = Repository::open(&path).unwrap();
    let mut b = Repository::open(&path).unwrap();
    a.create(draft(), now).unwrap();
    assert!(a.claim(now).unwrap().is_empty());
    a.set_notifications(true).unwrap();
    let one = a.claim(now).unwrap();
    assert_eq!(one.len(), 1);
    assert!(b.claim(now).unwrap().is_empty());
    let later = now + TimeDelta::minutes(2);
    let two = b.claim(later).unwrap();
    assert_eq!(two.len(), 1);
    a.settle(&one, true, later).unwrap();
    assert!(
        a.delivery_states()
            .unwrap()
            .values()
            .any(|s| s == "processing")
    );
    b.settle(&two, true, later).unwrap();
    drop(a);
    let mut reopened = Repository::open(&path).unwrap();
    assert!(reopened.notifications().unwrap());
    assert!(
        reopened
            .claim(later + TimeDelta::minutes(5))
            .unwrap()
            .is_empty()
    );
}
#[test]
fn delayed_retry_limit_and_expired_plans() {
    let mut repo = Repository::open(":memory:").unwrap();
    let now = Utc::now();
    repo.set_notifications(true).unwrap();
    repo.create(draft(), now).unwrap();
    for m in [0, 1, 6] {
        let t = now + TimeDelta::minutes(m);
        let claims = repo.claim(t).unwrap();
        assert_eq!(claims.len(), 1);
        repo.settle(&claims, false, t).unwrap();
        assert!(repo.claim(t + TimeDelta::seconds(59)).unwrap().is_empty());
    }
    assert!(repo.claim(now + TimeDelta::minutes(20)).unwrap().is_empty());
    assert!(
        repo.delivery_states()
            .unwrap()
            .values()
            .any(|s| s == "failed")
    );
    repo.create(draft(), now).unwrap();
    assert!(repo.claim(now + TimeDelta::hours(2)).unwrap().is_empty());
    assert_eq!(repo.claim(now + TimeDelta::hours(4)).unwrap().len(), 2);
}
