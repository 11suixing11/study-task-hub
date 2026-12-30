use super::*;
use serde_json::json;

const ID: &str = "chaoxing";
const SIGN_IN: &str = "https://passport.chaoxing.com/login";

fn navigation() -> Navigation {
    Navigation {
        platform: ID.into(),
        target: RefCell::new(portal::home(ID).unwrap().to_owned()),
        load: Cell::new(Load::Waiting),
    }
}

#[test]
fn sign_in_is_site_scoped_and_never_readable() {
    let nav = navigation();
    nav.load.set(Load::Login);
    assert!(nav.start(SIGN_IN, Some(1)));
    for uri in [
        "http://passport.chaoxing.com/login",
        "https://chaoxing.com.example.invalid/",
        "https://example.invalid@chaoxing.com/",
        "https://chaoxing.com:8443/",
        "file:///test",
        "about:blank",
        portal::home("mooc").unwrap(),
    ] {
        assert!(!nav.start(uri, Some(2)));
    }
    nav.completed(1, true, 200);
    assert_eq!(nav.load.get(), Load::Login);
    assert_eq!(nav.verify(portal::home(ID).unwrap()), Err(CHANGED));
}

#[test]
fn reader_rejects_redirects_and_late_success() {
    let url = portal::home(ID).unwrap();
    for other in [
        SIGN_IN,
        "https://example.invalid/",
        "https://mooc1.chaoxing.com/course/23",
    ] {
        let nav = navigation();
        assert!(nav.start(url, Some(7)));
        assert!(!nav.start(other, Some(7)));
        nav.completed(7, true, 200);
        assert!(nav.verify(url).is_err());
    }
    let nav = navigation();
    assert!(!nav.start(url, None));
    nav.target.replace(SIGN_IN.to_owned());
    nav.load.set(Load::Waiting);
    assert!(!nav.start(SIGN_IN, Some(8)));
}

#[test]
fn an_official_task_link_cannot_be_used_as_a_list() {
    let task = "https://mooc1.chaoxing.com/work/321";
    assert!(portal::allowed(ID, task));
    assert!(!list_url(ID, task));
    let nav = navigation();
    nav.target.replace(task.to_owned());
    assert!(!nav.start(task, Some(5)));
    nav.completed(5, true, 200);
    assert_eq!(nav.verify(task), Err(BLOCKED));
}

#[test]
fn only_a_matching_completed_navigation_authorizes_a_snapshot() {
    let nav = navigation();
    let url = portal::home(ID).unwrap();
    nav.completed(1, true, 200);
    assert!(nav.verify(url).is_err());
    assert!(nav.start(url, Some(2)));
    nav.changed();
    nav.completed(1, true, 200);
    assert!(nav.verify(url).is_err());
    nav.completed(2, true, 200);
    assert_eq!(nav.verify(url), Ok(()));
    assert_eq!(nav.verify(SIGN_IN), Err(CHANGED));
    nav.changed();
    nav.completed(2, true, 200);
    assert_eq!(nav.verify(url), Err(CHANGED));
}

#[test]
fn failed_navigation_and_access_controls_do_not_produce_empty_lists() {
    let url = portal::home(ID).unwrap();
    for (ok, status, issue) in [
        (false, 200, NETWORK),
        (true, 204, NETWORK),
        (true, 401, LOGIN),
        (false, 403, BLOCKED),
        (true, 429, LIMIT),
    ] {
        let nav = navigation();
        assert!(nav.start(url, Some(1)));
        nav.completed(1, ok, status);
        assert_eq!(nav.verify(url), Err(issue));
    }
    assert_eq!(decode(r#"{"status":"login","rows":[]}"#), Err(LOGIN));
    assert_eq!(decode(r#"{"status":"blocked","rows":[]}"#), Err(BLOCKED));
    for raw in ["null", "合成内容", "{}", r#"{"status":"unexpected"}"#] {
        assert_eq!(decode(raw), Err(INVALID));
    }
    let large = " ".repeat(MAX_JSON_BYTES + 1);
    assert_eq!(decode(&large), Err("官网列表超过读取上限"));
}

#[test]
fn spa_requires_consecutive_matching_lists_even_when_empty() {
    let mut last = None;
    let empty = json!({"status":"ok", "rows":[]});
    let rows = json!({"status":"ok", "rows":[{"name":"合成课程"}]});
    let unknown = json!({"status":"unknown", "rows":[]});
    assert!(settled(empty.clone(), &mut last, true).is_none());
    assert!(settled(unknown.clone(), &mut last, true).is_none());
    assert!(settled(empty.clone(), &mut last, true).is_none());
    assert!(settled(rows.clone(), &mut last, true).is_none());
    assert!(settled(json!({"status":"pending"}), &mut last, false).is_none());
    assert!(settled(rows.clone(), &mut last, false).is_none());
    assert_eq!(settled(rows.clone(), &mut last, false), Some(rows));
    assert!(settled(empty.clone(), &mut last, false).is_none());
    assert_eq!(settled(empty.clone(), &mut last, false), Some(empty));
    assert_eq!(settled(unknown.clone(), &mut last, false), Some(unknown));
}

#[test]
fn cancelled_jobs_and_unknown_platforms_never_open_a_profile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("isolated");
    let sel = Selection::default();
    for job in [Job::Login, Job::Catalog, Job::Sync, Job::Clear] {
        let cancelled = run(&path, ID, job, &sel, &AtomicBool::new(true));
        assert_eq!(cancelled.err(), Some(CANCEL));
        let unknown = run(&path, "unknown", job, &sel, &AtomicBool::new(false));
        assert_eq!(unknown.err(), Some("未知平台"));
        assert!(!path.exists());
    }
}
