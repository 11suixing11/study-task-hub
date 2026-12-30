use chrono::{DateTime, Utc};
use study_task_store::{
    CourseBatch, CourseHealth, CourseStatus, REVIEW, Repository, Selection, SyncBatch, SyncInbox,
    open_development_database,
};
use tempfile::tempdir;

const FAILED: Option<&str> = Some("网络异常");

fn at(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).unwrap()
}

fn select(repo: &mut Repository, keys: &[&str], automatic: bool) -> Selection {
    let mut sel = repo.selection().unwrap();
    sel.keys = keys.iter().map(|&key| key.to_owned()).collect();
    sel.automatic = automatic;
    repo.select_pta(&sel, at(0)).unwrap()
}

fn record(
    repo: &mut Repository,
    sel: &Selection,
    ms: i64,
    retry: Option<&str>,
    results: &[(&str, Option<&'static str>)],
) {
    let batch = SyncBatch {
        retry: retry.map(|key| repo.pta_inbox().unwrap().retry(Some(key)).unwrap()),
        issue: results.is_empty().then_some("目录读取失败"),
        courses: results
            .iter()
            .map(|&(key, issue)| CourseBatch {
                key: key.to_owned(),
                issue,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    repo.record_pta(sel, &batch, at(ms - 1), at(ms)).unwrap();
}

fn check(inbox: &SyncInbox, key: &str, complete: Option<i64>, failures: u32) {
    assert_eq!(
        inbox.health[key],
        CourseHealth {
            last_complete: complete.map(at),
            consecutive_failures: failures,
        },
        "{key}"
    );
}

#[test]
fn full_reads_and_single_retries_follow_commit_order_across_restart() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("isolated.db");
    let mut repo = Repository::open(&path).unwrap();
    let sel = select(&mut repo, &["a", "b"], false);
    assert!(repo.pta_inbox().unwrap().health.is_empty());

    // Clocks can go backwards and two runs can finish in the same millisecond.
    record(&mut repo, &sel, 90, None, &[("a", None), ("b", FAILED)]);
    record(&mut repo, &sel, 80, None, &[("a", FAILED), ("b", FAILED)]);
    record(&mut repo, &sel, 80, Some("a"), &[("a", FAILED)]);
    let failed = repo.pta_inbox().unwrap();
    check(&failed, "a", Some(90), 2);
    check(&failed, "b", None, 2);

    record(&mut repo, &sel, 70, Some("b"), &[]);
    let unread = repo.pta_inbox().unwrap();
    assert_eq!(unread.health, failed.health);
    assert_eq!(unread.count(CourseStatus::Failed), 2);
    record(&mut repo, &sel, 60, Some("a"), &[("a", None)]);
    drop(repo);

    let mut repo = Repository::open(&path).unwrap();
    let restored = repo.pta_inbox().unwrap();
    check(&restored, "a", Some(60), 0);
    check(&restored, "b", None, 2);
    assert!(restored.retry(Some("a")).is_none());
    assert!(restored.retry(Some("b")).is_some());
    record(&mut repo, &sel, 50, None, &[("a", FAILED), ("b", None)]);
    let next = repo.pta_inbox().unwrap();
    check(&next, "a", Some(60), 1);
    check(&next, "b", Some(50), 0);
}

#[test]
fn review_breaks_a_streak_but_a_global_failure_only_resets_coverage() {
    let mut repo = Repository::open(":memory:").unwrap();
    let sel = select(&mut repo, &["a"], false);
    record(&mut repo, &sel, 10, None, &[]);
    assert!(repo.pta_inbox().unwrap().health.is_empty());
    record(&mut repo, &sel, 20, None, &[("a", None)]);
    record(&mut repo, &sel, 30, None, &[("a", FAILED)]);
    record(&mut repo, &sel, 40, Some("a"), &[("a", Some(REVIEW))]);
    let review = repo.pta_inbox().unwrap();
    check(&review, "a", Some(20), 0);
    assert_eq!(review.courses["a"].status, CourseStatus::Review);
    assert!(review.retry(None).is_none());

    record(&mut repo, &sel, 50, None, &[("a", FAILED)]);
    record(&mut repo, &sel, 60, None, &[]);
    let unread = repo.pta_inbox().unwrap();
    check(&unread, "a", Some(20), 1);
    assert!(unread.courses.is_empty() && unread.retry(None).is_none());
    record(&mut repo, &sel, 70, None, &[("a", FAILED)]);
    check(&repo.pta_inbox().unwrap(), "a", Some(20), 2);
}

#[test]
fn changing_selection_resets_even_retained_courses_but_toggling_auto_does_not() {
    let mut repo = Repository::open(":memory:").unwrap();
    let sel = select(&mut repo, &["a", "b"], false);
    record(&mut repo, &sel, 10, None, &[("a", None), ("b", FAILED)]);
    let auto = select(&mut repo, &["a", "b"], true);
    assert!(auto.automatic && auto.revision > sel.revision);
    record(&mut repo, &auto, 20, None, &[("a", FAILED), ("b", FAILED)]);
    let inbox = repo.pta_inbox().unwrap();
    check(&inbox, "a", Some(10), 1);
    check(&inbox, "b", None, 2);

    let single = select(&mut repo, &["a"], true);
    assert!(repo.pta_inbox().unwrap().health.is_empty());
    record(&mut repo, &single, 30, None, &[("a", FAILED)]);
    let reset = repo.pta_inbox().unwrap();
    assert_eq!(reset.health.len(), 1);
    check(&reset, "a", None, 1);
    select(&mut repo, &["a", "b"], true);
    assert!(repo.pta_inbox().unwrap().health.is_empty());
}

#[test]
fn legacy_reports_only_count_finished_pta_results_for_selected_courses() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("legacy.db");
    let db = open_development_database(&path).unwrap();
    db.execute_batch(
        r#"INSERT INTO settings VALUES('course-recording:pta',
             '{"Revision":7,"SelectionConfirmed":true,"PreviewPta":true,"PreviewClasses":["a","b","c","d"]}');
           INSERT INTO sync_runs VALUES
             ('first','pta',1,2,'partial','{"selected":4,"read":3,"requests":8}','网络异常'),
             ('next','pta',3,4,'partial','{"selected":4,"read":2,"requests":7}','网络异常'),
             ('other','mooc',5,6,'ok','{}',NULL),
             ('open','pta',7,NULL,'ok','{}',NULL);
           INSERT INTO sync_course_results VALUES
             ('first','a','ok',0,0,NULL),
             ('first','b','partial',1,0,'网络异常'),
             ('first','c','partial',0,0,'网络异常'),
             ('next','a','partial',2,1,'网络异常'),
             ('next','b','partial',1,1,'状态或时间待核对'),
             ('next','unselected','ok',0,0,NULL),
             ('other','a','ok',0,0,NULL),
             ('open','a','ok',0,0,NULL);"#,
    )
    .unwrap();
    drop(db);

    let mut repo = Repository::open(&path).unwrap();
    let inbox = repo.pta_inbox().unwrap();
    assert_eq!(inbox.health.len(), 3);
    check(&inbox, "a", Some(2), 1);
    check(&inbox, "b", None, 0);
    check(&inbox, "c", None, 1);
    assert!(!inbox.health.contains_key("d"));
    assert!(!inbox.courses.contains_key("c"));
    assert_eq!(inbox.count(CourseStatus::Review), 1);
    record(&mut repo, &inbox.selection, 8, Some("a"), &[("a", FAILED)]);
    check(&repo.pta_inbox().unwrap(), "a", Some(2), 2);
    select(&mut repo, &["a"], false);
    assert!(repo.pta_inbox().unwrap().health.is_empty());
}
