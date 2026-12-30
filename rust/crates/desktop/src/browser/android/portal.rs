pub(crate) use super::Job;
use super::*;
use study_task_android_bridge::list_url;
use study_task_app::portal as service;

#[path = "../portal/script.rs"]
mod script;

fn fetch(view: &View, id: &str, url: &str, mode: &str, stop: &AtomicBool) -> Outcome<Value> {
    if !list_url(id, url) || !matches!(mode, "courses" | "tasks") {
        return Err(BLOCKED);
    }
    let deadline = until(30);
    // A fresh WebView for every request prevents fragment-only navigations
    // from accidentally reusing the preceding list's DOM.
    let doc = view
        .request(Action::List, url, 0, "", stop, deadline)?
        .document;
    let script = script::script(id, mode);
    let grace = until(4);
    let mut previous = None;
    loop {
        let value = evaluate(view, &doc, &script, stop, deadline)?;
        match value["status"].as_str() {
            Some("login") => return Err(LOGIN),
            Some("blocked") => return Err(BLOCKED),
            Some("pending") => previous = None,
            Some("unknown") if Instant::now() < grace => previous = None,
            Some("ok") if previous.as_ref() != Some(&value) => previous = Some(value),
            Some("ok" | "unknown" | "limit") => return Ok(value),
            _ => return Err("无法识别官网列表"),
        }
        for _ in 0..10 {
            view.check(stop)?;
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

pub(crate) fn run(
    path: &Path,
    id: &str,
    job: Job,
    sel: &Selection,
    stop: &AtomicBool,
) -> Outcome<service::Report> {
    check_stop(stop)?;
    let home = service::home(id).ok_or("未知平台")?;
    if job == Job::Clear {
        clear(path, id, stop)?;
        return Ok(service::Report::default());
    }
    if !list_url(id, home) {
        return Err(BLOCKED);
    }
    if job == Job::Login {
        login(path, id, home, stop)?;
    }
    let view = View::new(path, id, Action::List, stop)?;
    let mut gate = Ok(());
    let report = service::run(
        id,
        (job == Job::Sync).then_some(sel),
        &crate::system::Local,
        |url, mode| {
            gate?;
            let reply = fetch(&view, id, url, mode, stop);
            if let Err(reason @ (LOGIN | DENIED | LIMIT | CANCEL | CHANGED | BLOCKED)) = reply {
                gate = Err(reason);
            }
            reply
        },
    );
    check_stop(stop)?;
    gate?;
    report
}
