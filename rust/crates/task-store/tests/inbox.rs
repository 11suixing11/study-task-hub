use chrono::Utc;
use study_task_store::*;
use tempfile::tempdir;

#[test]
fn v02_report_and_retry_survive_restart_without_leaking_labels_to_diagnostics() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("isolated.db");
    let db = open_development_database(&path).unwrap();
    db.execute_batch(r#"
        INSERT INTO settings VALUES('course-recording:pta',
          '{"Revision":7,"SelectionConfirmed":true,"PreviewPta":true,"PreviewAuto":true,"PreviewClasses":["a","b","c"]}');
        INSERT INTO sync_runs VALUES('old','pta',1,2,'partial','{"selected":3,"read":3,"requests":10}','网络异常');
        INSERT INTO sync_course_results VALUES('old','a','ok',0,0,NULL),
          ('old','b','partial',1,0,'网络异常'),('old','c','partial',1,1,'状态或时间待核对');
        INSERT INTO sync_runs VALUES('other','mooc',3,4,'ok','{}',NULL);
        INSERT INTO sync_course_results VALUES('other','b','ok',0,0,NULL);
    "#).unwrap();
    let mut repo = Repository::open(&path).unwrap();
    let legacy = repo.pta_inbox().unwrap();
    assert_eq!(legacy.count(CourseStatus::Complete), 1);
    assert_eq!(legacy.count(CourseStatus::Review), 1);
    let plan = legacy.retry(None).unwrap();
    assert_eq!(plan.keys().len(), 1);
    assert!(plan.keys().contains("b"));
    let batch = SyncBatch {
        retry: Some(plan),
        requests: 6,
        courses: vec![CourseBatch {
            key: "b".into(),
            name: "私有课程名".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    repo.record_pta(&legacy.selection, &batch, Utc::now(), Utc::now())
        .unwrap();
    drop(repo);
    let mut repo = Repository::open(&path).unwrap();
    let inbox = repo.pta_inbox().unwrap();
    assert_eq!(inbox.names["b"], "私有课程名");
    assert_eq!(inbox.count(CourseStatus::Complete), 2);
    assert!(inbox.selection.automatic && inbox.retry(None).is_none());
    assert!(inbox.latest.unwrap().retry);
    assert_eq!(db.query_row("SELECT count(*) FROM sync_runs WHERE coverage LIKE '%私有课程名%' OR error_code LIKE '%私有课程名%'",[],|r|r.get::<_,u32>(0)).unwrap(),0);
    let mut sel = inbox.selection;
    sel.keys.clear();
    repo.select_pta(&sel, Utc::now()).unwrap();
    assert!(repo.pta_inbox().unwrap().latest.is_none());
    assert!(
        db.query_row(
            "SELECT value NOT LIKE '%私有课程名%' FROM settings WHERE key='course-recording:pta'",
            [],
            |r| r.get::<_, bool>(0)
        )
        .unwrap()
    );
}

#[test]
fn a_write_failure_rolls_back_the_run_course_names_and_retry_scope() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("test.db");
    let mut repo = Repository::open(&path).unwrap();
    let sel = repo
        .select_pta(
            &Selection {
                keys: ["a".to_owned()].into(),
                ..Default::default()
            },
            Utc::now(),
        )
        .unwrap();
    let mut batch = SyncBatch {
        courses: vec![CourseBatch {
            key: "a".into(),
            issue: Some("网络异常"),
            ..Default::default()
        }],
        ..Default::default()
    };
    repo.record_pta(&sel, &batch, Utc::now(), Utc::now())
        .unwrap();
    batch.retry = repo.pta_inbox().unwrap().retry(None);
    batch.courses[0].name = "课程".into();
    batch.courses[0].issue = None;
    let db = open_development_database(&path).unwrap();
    db.execute_batch("CREATE TRIGGER fail_record BEFORE UPDATE ON settings BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    assert!(
        repo.record_pta(&sel, &batch, Utc::now(), Utc::now())
            .is_err()
    );
    let inbox = repo.pta_inbox().unwrap();
    assert!(inbox.names.is_empty() && inbox.retry(None).is_some());
    db.execute_batch("DROP TRIGGER fail_record").unwrap();
    repo.record_pta(&sel, &batch, Utc::now(), Utc::now())
        .unwrap();
    assert_eq!(repo.pta_inbox().unwrap().count(CourseStatus::Complete), 1);
}
