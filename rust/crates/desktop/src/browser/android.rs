//! Android WebView transport for the same read-only services as desktop.
use serde_json::Value;
use std::{
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
use study_task_android_bridge::{
    Action, BLOCKED, CHANGED, Document, MAX_JSON, Outcome, View, check_stop,
};
use study_task_app::pta::{self, CANCEL, DENIED, LIMIT, LOGIN};
use study_task_store::{RetryPlan, Selection};

#[path = "android/classroom.rs"]
pub(crate) mod classroom;
#[path = "android/portal.rs"]
pub(crate) mod portal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Login,
    Catalog,
    Sync,
    Clear,
}

fn until(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds)
}

fn login(path: &Path, id: &str, url: &str, stop: &AtomicBool) -> Outcome<()> {
    let view = View::new(path, id, Action::Login, stop)?;
    view.request(Action::Login, url, 0, "", stop, until(900))?;
    Ok(())
}

fn clear(path: &Path, id: &str, stop: &AtomicBool) -> Outcome<()> {
    View::new(path, id, Action::Clear, stop)?.request(Action::Clear, "", 0, "", stop, until(25))?;
    Ok(())
}

fn evaluate(
    view: &View,
    doc: &Document,
    script: &str,
    stop: &AtomicBool,
    deadline: Instant,
) -> Outcome<Value> {
    let href = Value::String(doc.source.clone());
    let script = format!(
        r#"(() => {{
        if (document.visibilityState !== 'visible' || location.href !== {href}
            || document.readyState !== 'complete') return null;
        return ({script});
    }})()"#
    );
    let reply = view.request(
        Action::Evaluate,
        &doc.source,
        doc.generation,
        &script,
        stop,
        deadline,
    )?;
    view.check(stop)?;
    let result: Value = serde_json::from_str(&reply.body).map_err(|_| "页面返回内容无法识别")?;
    if result.is_null() {
        return Err(CHANGED);
    }
    Ok(result)
}

fn get(view: &View, url: &str, stop: &AtomicBool) -> Outcome<Value> {
    let deadline = until(25);
    let doc = view
        .request(Action::Json, url, 0, "", stop, deadline)?
        .document;
    // No Java cookie export or second HTTP client. Read only the response to
    // this exact top-level navigation, never the text of an HTML login page.
    let body = evaluate(
        view,
        &doc,
        r#"(() => {
        if (document.contentType !== 'application/json') return null;
        const pre = document.querySelector('body > pre:only-of-type');
        if (!pre || pre.childElementCount || pre.textContent.length > 4194304) return null;
        return pre.textContent;
    })()"#,
        stop,
        deadline,
    )?;
    let text = body.as_str().ok_or(LOGIN)?;
    if text.len() > MAX_JSON {
        return Err("响应超过上限");
    }
    serde_json::from_str(text).map_err(|_| "未识别的数据结构")
}

pub fn run(
    path: &Path,
    job: Job,
    selection: &Selection,
    retry: Option<&RetryPlan>,
    stop: &AtomicBool,
) -> Outcome<pta::Report> {
    check_stop(stop)?;
    if job == Job::Clear {
        clear(path, "pta", stop)?;
        return Ok(pta::Report::default());
    }
    if job == Job::Login {
        login(
            path,
            "pta",
            "https://pintia.cn/auth/login?redirect=https%3A%2F%2Fpintia.cn%2Fcourse-class",
            stop,
        )?;
    }
    let view = View::new(path, "pta", Action::Json, stop)?;
    let mut gate = Ok(());
    let report = pta::run_scoped(
        |url| {
            gate?;
            let reply = get(&view, url, stop);
            if let Err(reason @ (LOGIN | DENIED | LIMIT | CANCEL | CHANGED | BLOCKED)) = reply {
                gate = Err(reason);
            }
            reply
        },
        (job == Job::Sync).then_some(selection),
        retry,
        &crate::system::Local,
    );
    check_stop(stop)?;
    gate?;
    Ok(report)
}
