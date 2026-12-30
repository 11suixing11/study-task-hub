use super::*;
use serde_json::{Value, json};
use std::time::Duration;

fn doc() -> Document {
    Document {
        source: "https://pintia.cn/problem-sets/1".into(),
        generation: 7,
    }
}

fn scan(state: &mut Review, complete: bool) {
    let command = json!({"op":"scan"});
    state.begin(&command, &doc()).unwrap();
    state.finish(
        &command,
        doc(),
        &json!({"status":"scanned", "complete":complete,"questions":[{"id":1}]}),
    );
}

fn command(op: &str) -> Value {
    json!({"op":op, "expected":[{"id":1}],"answers":[["test"]]})
}

fn fill(state: &mut Review, complete: bool) {
    scan(state, complete);
    state.begin(&command("fill"), &doc()).unwrap();
    state.finish(
        &command("fill"),
        doc(),
        &json!({"status":"filled","count":1}),
    );
}

#[test]
fn origins_and_list_routes_are_not_interchangeable() {
    for platform in [
        "chaoxing",
        "yuketang",
        "changjiang",
        "xuetang",
        "mooc",
        "ucampus",
        "zhihuishu",
    ] {
        let home = portal::home(platform).unwrap();
        assert!(allowed(Action::List, platform, home, home));
        assert!(!allowed(
            Action::List,
            platform,
            home,
            &format!("{home}#changed")
        ));
        assert!(!allowed(Action::Study, "pta", home, home));
    }
    let api = "https://passport.pintia.cn/api/u/current";
    assert!(allowed(Action::Json, "pta", api, api));
    assert!(!allowed(
        Action::Json,
        "pta",
        api,
        "https://pintia.cn/api/other"
    ));
    assert!(allowed(Action::Study, "demo", "", DEMO_URL));
    assert!(!allowed(Action::Study, "demo", "", api));
    for bad in [
        "file:///tmp/example",
        "intent://example",
        "javascript:alert(1)",
        "http://pintia.cn/",
        "https://pintia.cn.invalid/",
        "https://pintia.cn@other.invalid/",
        "about:blank",
    ] {
        assert!(!allowed(Action::Login, "pta", "", bad));
        assert!(!allowed(Action::Study, "pta", "", bad));
    }
}

#[test]
fn changed_generation_or_origin_consumes_review() {
    for changed in [
        Document {
            generation: 8,
            ..doc()
        },
        Document {
            source: "https://pintia.cn/other".into(),
            ..doc()
        },
    ] {
        let mut state = Review::default();
        let review = json!({"op":"scan","review":true});
        assert!(state.begin(&review, &doc()).is_err());
        scan(&mut state, true);
        assert_eq!(state.begin(&review, &changed), Err(CHANGED));
        assert!(state.begin(&command("fill"), &doc()).is_err());
        scan(&mut state, true);
        assert!(state.begin(&command("fill"), &changed).is_err());
    }
}

#[test]
fn incomplete_or_stale_answers_never_authorize_submit() {
    let mut state = Review::default();
    fill(&mut state, false);
    assert!(state.begin(&command("submit"), &doc()).is_err());
    scan(&mut state, true);
    let mut mismatched = command("fill");
    mismatched["expected"][0]["id"] = json!(2);
    assert!(state.begin(&mismatched, &doc()).is_err());
    for bad in [json!([null]), json!([]), json!([[]]), json!([[" "]])] {
        scan(&mut state, true);
        let mut request = command("fill");
        request["answers"] = bad;
        state.begin(&request, &doc()).unwrap();
        state.finish(&request, doc(), &json!({"status":"filled","count":1}));
        request["op"] = json!("submit");
        assert!(state.begin(&request, &doc()).is_err());
    }
    fill(&mut state, true);
    let mut changed = command("submit");
    changed["answers"] = json!([["other"]]);
    assert!(state.begin(&changed, &doc()).is_err());
}

#[test]
fn submit_authority_is_consumed_before_dialog_or_timeout() {
    let mut state = Review::default();
    fill(&mut state, true);
    state.begin(&command("submit"), &doc()).unwrap();
    assert!(state.begin(&command("submit"), &doc()).is_err());
    assert!(state.begin(&json!({"op":"receipt"}), &doc()).is_ok());
    assert!(state.begin(&json!({"op":"unknown"}), &doc()).is_err());
}

#[test]
fn stale_tickets_close_and_lifecycle_cancellation() {
    let id = next_id().unwrap();
    let ticket = next_id().unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    let mut session = Session {
        id,
        platform: "pta".into(),
        mode: Action::Study,
        target: doc().source,
        pending: Some(Pending {
            ticket,
            until: Instant::now() + Duration::from_secs(3),
            tx,
        }),
    };
    assert!(session.allows(&doc().source));
    assert!(session.take(id + 1, ticket).is_none());
    assert!(session.take(id, ticket + 1).is_none());
    let mut request = session.take(id, ticket).unwrap();
    assert!(session.take(id, ticket).is_none());
    request.tx.try_send(Err(failure(429))).ok().unwrap();
    assert!(matches!(rx.recv(), Ok(Err(LIMIT))));
    request.until = Instant::now();
    session.pending = Some(request);
    assert!(session.take(id, ticket).is_none());
    *ACTIVE.lock().unwrap() = Some(session);
    stop_session(id + 1);
    assert!(ACTIVE.lock().unwrap().is_some());
    stop_session(0);
    assert!(rx.recv().is_err());
    FOREGROUND.store(true, Ordering::Release);
    assert!(check_stop(&AtomicBool::new(false)).is_ok());
    assert!(check_stop(&AtomicBool::new(true)).is_err());
    FOREGROUND.store(false, Ordering::Release);
    assert!(check_stop(&AtomicBool::new(false)).is_err());
}
