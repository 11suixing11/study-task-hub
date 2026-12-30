//! The GTK main thread lives in a separate executable. The desktop worker
//! owns one private pipe pair and never touches GTK, WebKit, or cookies.
#[path = "linux/classroom.rs"]
pub(crate) mod classroom;
#[path = "linux/client.rs"]
mod client;
#[path = "linux/portal.rs"]
pub(crate) mod portal;

use crate::system::Local;
use client::Client;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use study_task_app::pta::{self, CANCEL, DENIED, LIMIT, LOGIN, NETWORK};
use study_task_store::{RetryPlan, Selection};
use study_webview_linux::{Purpose, Request};

const INIT: &str = "无法启动独立 WebKitGTK 窗口";
const CHANGED: &str = "页面已变化，请重新扫描";
const BLOCKED: &str = "页面访问受限";
type Outcome<T> = Result<T, &'static str>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Job {
    Login,
    Catalog,
    Sync,
    Clear,
}

fn check(stop: &AtomicBool) -> Outcome<()> {
    if stop.load(Ordering::Acquire) {
        Err(CANCEL)
    } else {
        Ok(())
    }
}

pub fn run(
    path: &Path,
    job: Job,
    selection: &Selection,
    retry: Option<&RetryPlan>,
    stop: &AtomicBool,
) -> Outcome<pta::Report> {
    let client = Client::new(path, "pta", Purpose::Metadata, stop)?;
    if job == Job::Clear {
        client.call(Request::Clear, stop)?;
        return Ok(pta::Report::default());
    }
    if job == Job::Login {
        client.call(Request::Login, stop)?;
    }
    let report = pta::run_scoped(
        |url| client.call(Request::Get(url.to_owned()), stop),
        (job == Job::Sync).then_some(selection),
        retry,
        &Local,
    );
    check(stop)?;
    Ok(report)
}

#[cfg(test)]
#[path = "linux/tests.rs"]
mod tests;
