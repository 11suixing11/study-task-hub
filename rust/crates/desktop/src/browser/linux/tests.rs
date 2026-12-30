use super::*;
use serde_json::json;
use study_webview_linux::Document;

#[test]
fn linux_rejects_untrusted_source_and_pre_cancelled_calls() {
    let path = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    for (platform, target) in [
        ("demo", "about:blank"),
        ("pta", "https://pintia.cn.invalid/"),
        ("mooc", "http://127.0.0.1/"),
        ("chaoxing", "https://www.yuketang.cn/"),
    ] {
        assert!(classroom::Page::open(path.path(), platform, Some(target), &stop).is_err());
    }
    stop.store(true, Ordering::Release);
    assert!(matches!(
        classroom::Page::open(path.path(), "demo", None, &stop),
        Err(CANCEL)
    ));
    assert!(path.path().read_dir().unwrap().next().is_none());
}

#[test]
#[ignore = "requires Xvfb and the adjacent Linux helper binary"]
fn linux_xvfb_review_fill_once_and_real_demo_receipt() {
    let path = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let page = classroom::Page::open(path.path(), "demo", None, &stop).unwrap();
    let exec = |cmd| page.execute(&cmd, &stop);
    let scan = exec(json!({"op":"scan"})).unwrap();
    assert!(scan["status"] == "scanned" && scan["complete"] == true);
    assert_eq!(scan["questions"].as_array().unwrap().len(), 4);
    assert!(exec(json!({"op":"receipt"})).unwrap()["status"] == "pending");
    let request = |op: &str| {
        json!({"op":op,"expected":scan["questions"],
        "answers":[["5"],["2","4"],["Cargo"],["周一","周二"]]})
    };
    let reply = exec(request("fill")).unwrap();
    assert!(reply["status"] == "filled" && reply["count"] == 4);
    // A plain fill carries no submit approval.
    assert!(exec(request("submit")).is_err());
    assert!(exec(json!({"op":"receipt"})).unwrap()["status"] == "pending");
    assert!(exec(json!({"op":"scan","review":true})).is_err());
    exec(json!({"op":"scan"})).unwrap();
    exec(json!({"op":"scan","review":true})).unwrap();
    let mut partial = request("fill");
    partial["answers"][2] = serde_json::Value::Null;
    assert!(exec(partial).unwrap()["count"] != 4);
    assert!(exec(request("submit")).is_err());
    exec(json!({"op":"scan"})).unwrap();
    exec(json!({"op":"scan","review":true})).unwrap();
    assert!(exec(request("fill")).unwrap()["count"] == 4);
    assert!(exec(request("submit")).unwrap()["status"] == "sent");
    assert!(exec(request("submit")).is_err());
    assert!(exec(json!({"op":"receipt"})).unwrap()["status"] == "confirmed");
    let play = exec(json!({"op":"play","rate":1.25,"next":false})).unwrap();
    assert!(matches!(
        play["status"].as_str(),
        Some("starting" | "playing")
    ));
    std::thread::sleep(std::time::Duration::from_millis(550));
    let tick = exec(json!({"op":"tick","rate":1.25,"next":false})).unwrap();
    assert!(matches!(
        tick["status"].as_str(),
        Some("playing" | "starting" | "blocked")
    ));
    assert!(exec(json!({"op":"pause"})).unwrap()["status"] == "paused");
    page.step(&stop).unwrap();
    stop.store(true, Ordering::Release);
    assert_eq!(page.step(&stop), Err(CANCEL));
    assert!(path.path().read_dir().unwrap().next().is_none());
}

#[test]
#[ignore = "requires Xvfb and the adjacent Linux helper binary"]
fn linux_xvfb_wrong_generation_profile_lock_and_metadata_separation() {
    let path = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let demo = Client::new(path.path(), "demo", Purpose::Classroom, &stop).unwrap();
    demo.call(Request::Open(None), &stop).unwrap();
    let mut document: Document =
        serde_json::from_value(demo.call(Request::Snapshot, &stop).unwrap()).unwrap();
    document.generation += 1;
    assert!(matches!(
        demo.call(
            Request::Execute {
                document,
                op: "scan".into(),
                script: "({status:'unexpected'})".into()
            },
            &stop
        ),
        Err(CHANGED)
    ));
    let reader = Client::new(path.path(), "pta", Purpose::Metadata, &stop).unwrap();
    assert!(matches!(
        reader.call(Request::Snapshot, &stop),
        Err(BLOCKED)
    ));
    assert!(matches!(
        reader.call(Request::Get("https://pintia.cn/api/submit".into()), &stop),
        Err(BLOCKED)
    ));
    assert!(Client::new(path.path(), "pta", Purpose::Metadata, &stop).is_err());
    let study = Client::new(path.path(), "pta", Purpose::Classroom, &stop).unwrap();
    assert!(matches!(study.call(Request::Clear, &stop), Err(BLOCKED)));
    reader.call(Request::Clear, &stop).unwrap();
    for name in ["webkit-study-pta", "webkit-sync-pta"] {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            path.path()
                .join(name)
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
}
