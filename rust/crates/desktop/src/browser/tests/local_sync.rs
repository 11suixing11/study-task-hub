use super::{View, serve_response};
use crate::system::Local;
use chrono::{TimeZone, Utc};
use std::{
    net::TcpListener,
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};
use study_task_app::{pta, read_link};
use study_task_domain::{DeadlineKind, Evidence, Source, State};
use study_task_store::{CourseStatus, Repository, Selection};

type Reply = (&'static str, u16, &'static str);
const PROFILE: Reply = ("/api/u/current", 200, r#"{"user":{"id":"91"}}"#);
const GROUPS: Reply = (
    "/api/user-groups/member-visible?page=0&limit=12",
    200,
    r#"{"total":1,"userGroups":[{"id":"92","name":"合成课程","type":"STUDENT_USER"}]}"#,
);
const CATALOG: Reply = (
    concat!(
        "/api/problem-sets?filter=%7B%22userGroupMemberJoinType%22%3A%22CLASS%22%7D",
        "&page=0&limit=30&orderBy=END_AT&asc=false"
    ),
    200,
    r#"{"total":0,"problemSets":[]}"#,
);
const SETS: Reply = (
    "/api/problem-sets/user-groups/92?page=0&limit=20&orderBy=END_AT",
    200,
    r#"{"total":1,"problemSets":[{"id":"93","name":"合成练习"}]}"#,
);
const EXAM: Reply = (
    "/api/problem-sets/93/exams",
    200,
    r#"{
        "problemSet":{"id":"93","name":"合成练习","type":"EXERCISE","timeType":"FIXED_TIME",
                      "startAt":"2028-03-01T08:00:00+08:00","endAt":"2028-03-10T23:00:00+08:00"},
        "exam":{"id":"94","userId":"91","problemSetId":"93","status":"PROCESSING",
                "ended":false,"endAt":"2028-03-05T14:15:00+08:00"}
    }"#,
);
const LINK: &str = "https://pintia.cn/problem-sets/93/exam/overview";

fn run_local(
    view: &View,
    stop: &AtomicBool,
    deadline: Instant,
    selection: Option<&Selection>,
    replies: &[Reply],
) -> pta::Report {
    let mut expected = replies.iter();
    let report = pta::run(
        |url| {
            let &(path, status, body) = expected.next().expect("多余的 PTA 请求");
            let origin = if path == PROFILE.0 {
                "https://passport.pintia.cn"
            } else {
                "https://pintia.cn"
            };
            assert!(url == format!("{origin}{path}"), "PTA 请求或顺序不符");
            assert!(Instant::now() < deadline, "本地同步超时");

            // 每次只开放一个本地请求，地址完全来自监听端口和固定样例。
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let line = format!("GET {path} HTTP/1.1\r\n");
            thread::scope(|scope| {
                let server = scope.spawn(move || {
                    serve_response(listener, deadline, line.as_bytes(), status, body)
                });
                let result = view.get(&format!("http://{addr}{path}"), stop);
                server.join().unwrap().unwrap();
                assert_eq!(
                    result.as_ref().err().copied(),
                    (status == 401).then_some(pta::LOGIN),
                    "local GET #{}",
                    replies.len() - expected.len()
                );
                result
            })
        },
        selection,
        &Local,
    );
    assert_eq!(expected.len(), 0, "缺少预期的 PTA 请求");
    assert_eq!(report.batch.requests, replies.len());
    report
}

#[test]
fn local_webview_pta_sync_survives_login_expiry_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("local-sync.db");
    let mut repo = Repository::open(&db).unwrap();
    let stop = AtomicBool::new(false);
    let profile = dir.path().join("profile");
    let view = View::new(&profile, &stop).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let run = |selection: Option<&Selection>, replies: &[Reply]| {
        run_local(&view, &stop, deadline, selection, replies)
    };

    let probe = run(None, &[PROFILE, GROUPS, CATALOG, PROFILE]);
    assert!(probe.batch.issue.is_none() && probe.batch.courses.is_empty());
    let catalog = probe.catalog.unwrap();
    assert_eq!(catalog.len(), 1);
    assert!(catalog.values().any(|name| name == "合成课程"));
    let selection = Selection {
        keys: catalog.into_keys().collect(),
        ..repo.selection().unwrap()
    };
    let selection = repo.select_pta(&selection, Utc::now()).unwrap();

    let start = Utc::now();
    let full = run(
        Some(&selection),
        &[PROFILE, GROUPS, CATALOG, PROFILE, SETS, EXAM, PROFILE],
    );
    assert!(full.batch.issue.is_none());
    assert_eq!(full.batch.courses.len(), 1);
    let course = &full.batch.courses[0];
    assert!(course.membership_complete && course.issue.is_none());
    assert_eq!((course.observed, course.rows.len()), (1, 1));
    let saved = repo
        .record_pta(&selection, &full.batch, start, Utc::now())
        .unwrap();
    assert_eq!(saved, 1);
    assert_eq!(repo.pta_inbox().unwrap().count(CourseStatus::Complete), 1);
    let before = repo.list().unwrap();
    assert_eq!(before.len(), 1);
    let cipher = repo.link(&before[0]).unwrap().unwrap();
    assert!(!cipher.is_empty());

    let start = Utc::now();
    let expired = run(Some(&selection), &[(PROFILE.0, 401, "{}")]);
    assert_eq!(expired.batch.issue, Some(pta::LOGIN));
    assert!(expired.catalog.is_none() && expired.batch.courses.is_empty());
    let saved = repo
        .record_pta(&selection, &expired.batch, start, Utc::now())
        .unwrap();
    assert_eq!(saved, 0);
    view.clear(&stop).unwrap();
    drop(view);
    drop(repo);

    let bytes = std::fs::read(&db).unwrap();
    assert!(!bytes.windows(LINK.len()).any(|w| w == LINK.as_bytes()));
    let repo = Repository::open(&db).unwrap();
    let inbox = repo.pta_inbox().unwrap();
    assert!(inbox.selection == selection);
    let latest = inbox.latest.unwrap();
    assert_eq!(latest.issue.as_deref(), Some(pta::LOGIN));
    assert_eq!(latest.failed_stage.as_deref(), Some("登录检查"));
    assert_eq!((latest.requests, latest.read, latest.saved), (1, 0, 0));
    let tasks = repo.list().unwrap();
    assert!(tasks == before, "登录失效后原任务应保持不变");
    let task = &tasks[0];
    assert_eq!(task.source, Source::Pta);
    assert_eq!(task.platform_id, "pta");
    assert!(selection.keys.contains(&task.recording_course_key));
    assert_eq!(task.course_name, "合成课程");
    assert_eq!(task.title, "合成练习");
    assert_eq!(task.state, State::Pending);
    assert_eq!(task.platform_observed_state, Some(State::Pending));
    assert_eq!(task.deadline_kind, DeadlineKind::Known);
    assert_eq!(task.deadline_evidence, Evidence::PlatformDate);
    assert_eq!(
        task.begin_utc,
        Utc.with_ymd_and_hms(2028, 3, 1, 0, 0, 0).single()
    );
    assert_eq!(
        task.trusted_deadline(),
        Utc.with_ymd_and_hms(2028, 3, 5, 6, 15, 0).single()
    );
    assert!(repo.link(task).unwrap() == Some(cipher));
    assert!(read_link(&repo, &Local, task).unwrap().as_deref() == Some(LINK));
    drop(repo);

    // WebView2 子进程可能在控制器关闭后才释放临时目录。
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until && profile.exists() && std::fs::remove_dir_all(&profile).is_err() {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(dir.close().is_ok(), "无法清理临时测试目录");
}
