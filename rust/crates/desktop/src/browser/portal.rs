//! The visible sign-in window and the read-only browser share only the site profile.
mod script;

use super::{
    CANCEL, INIT, LIMIT, LOGIN, MAX_JSON_BYTES, NETWORK, Outcome, View, pump, receive_until,
};
use crate::system::Local;
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use study_task_app::portal;
use study_task_store::Selection;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::UI::WindowsAndMessaging::{IsWindowVisible, SW_SHOW, SetWindowTextW, ShowWindow},
    core::{HSTRING, Interface, PWSTR},
};

const BLOCKED: &str = "页面访问受限";
const CHANGED: &str = "列表页面已变化，请重新同步";
const INVALID: &str = "无法识别官网列表";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Job {
    Login,
    Catalog,
    Sync,
    Clear,
}

fn check(stop: &AtomicBool) -> Outcome<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(CANCEL);
    }
    Ok(())
}

fn list_url(id: &str, url: &str) -> bool {
    portal::allowed(id, url) && portal::browse(id, url)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Load {
    Login,
    Waiting,
    Loading(u64),
    Ready,
    Failed(&'static str),
}

struct Navigation {
    platform: String,
    target: RefCell<String>,
    load: Cell<Load>,
}

impl Navigation {
    fn start(&self, uri: &str, number: Option<u64>) -> bool {
        if self.load.get() == Load::Login {
            return study_task_app::official(&self.platform, uri).is_ok();
        }
        // A redirect, even to a different valid list, cannot answer this request.
        if self.load.get() == Load::Waiting
            && let Some(number) = number
            && uri == self.target.borrow().as_str()
            && list_url(&self.platform, uri)
        {
            self.load.set(Load::Loading(number));
            return true;
        }
        let issue = if list_url(&self.platform, uri) {
            CHANGED
        } else if study_task_app::official(&self.platform, uri).is_ok()
            && !portal::allowed(&self.platform, uri)
        {
            LOGIN
        } else {
            BLOCKED
        };
        self.load.set(Load::Failed(issue));
        false
    }

    fn completed(&self, number: u64, success: bool, status: i32) {
        if self.load.get() == Load::Loading(number) {
            self.load.set(match status {
                200 if success => Load::Ready,
                401 => Load::Failed(LOGIN),
                403 => Load::Failed(BLOCKED),
                429 => Load::Failed(LIMIT),
                _ => Load::Failed(NETWORK),
            });
        }
    }

    fn changed(&self) {
        // History changes need not trigger another NavigationStarting. Invalidate
        // even if the page changes back before ExecuteScript completes.
        if self.load.get() == Load::Ready {
            self.load.set(Load::Failed(CHANGED));
        }
    }

    fn verify(&self, source: &str) -> Outcome<()> {
        if let Load::Failed(issue) = self.load.get() {
            return Err(issue);
        }
        if self.load.get() != Load::Ready
            || source != self.target.borrow().as_str()
            || !list_url(&self.platform, source)
        {
            return Err(CHANGED);
        }
        Ok(())
    }
}

struct Browser {
    view: View,
    nav: Rc<Navigation>,
}

impl Browser {
    fn open(path: &Path, id: &str, stop: &AtomicBool) -> Outcome<Self> {
        check(stop)?;
        let browser = Self {
            view: View::new(path, stop)?,
            nav: Rc::new(Navigation {
                platform: id.to_owned(),
                target: RefCell::default(),
                load: Cell::new(Load::Waiting),
            }),
        };
        browser.configure().map_err(|_| INIT)?;
        Ok(browser)
    }

    fn configure(&self) -> windows::core::Result<()> {
        let web = &self.view.web;
        let start = self.nav.clone();
        let change = self.nav.clone();
        let end = self.nav.clone();
        let mut token = 0;
        unsafe {
            web.cast::<ICoreWebView2_18>()?
                .add_LaunchingExternalUriScheme(
                    &LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
                        if let Some(args) = args {
                            args.SetCancel(true)?;
                        }
                        Ok(())
                    })),
                    &mut token,
                )?;
            web.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut uri = PWSTR::null();
                        let mut number = 0;
                        let uri = args
                            .Uri(&mut uri)
                            .map(|_| take_pwstr(uri))
                            .unwrap_or_default();
                        let number = args.NavigationId(&mut number).ok().map(|_| number);
                        if !start.start(&uri, number) {
                            args.SetCancel(true)?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.add_SourceChanged(
                &SourceChangedEventHandler::create(Box::new(move |_, _| {
                    change.changed();
                    Ok(())
                })),
                &mut token,
            )?;
            web.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut number = 0;
                        let mut success = Default::default();
                        let mut status = 0;
                        args.NavigationId(&mut number)?;
                        let ok = args.IsSuccess(&mut success).is_ok() && success.as_bool();
                        let _ = args
                            .cast::<ICoreWebView2NavigationCompletedEventArgs2>()
                            .and_then(|a| a.HttpStatusCode(&mut status));
                        end.completed(number, ok, status);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let settings = web.Settings()?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings
                .cast::<ICoreWebView2Settings3>()?
                .SetAreBrowserAcceleratorKeysEnabled(false)?;
            settings.SetIsScriptEnabled(true)?;
            self.view.ctrl.0.SetIsVisible(true)
        }
    }

    fn login(self, home: &str, stop: &AtomicBool) -> Outcome<()> {
        check(stop)?;
        let name = study_task_domain::platform_name(&self.nav.platform);
        let title = HSTRING::from(format!("{name} 官方登录 · 登录后关闭窗口以读取课程"));
        self.nav.load.set(Load::Login);
        unsafe {
            let window = self.view.window.0;
            SetWindowTextW(window, &title).map_err(|_| INIT)?;
            let _ = ShowWindow(window, SW_SHOW);
            self.view
                .web
                .Navigate(&HSTRING::from(home))
                .map_err(|_| INIT)?;
            let until = Instant::now() + Duration::from_secs(900);
            while IsWindowVisible(window).as_bool() {
                pump(stop, until)?;
            }
        }
        check(stop)
    }

    fn verify(&self, stop: &AtomicBool, until: Instant) -> Outcome<()> {
        check(stop)?;
        if Instant::now() >= until {
            return Err(NETWORK);
        }
        let mut source = PWSTR::null();
        unsafe {
            self.view.web.Source(&mut source).map_err(|_| CHANGED)?;
            self.nav.verify(&take_pwstr(source))
        }
    }

    fn scan(&self, script: &HSTRING, stop: &AtomicBool, until: Instant) -> Outcome<Value> {
        let (tx, rx) = mpsc::channel();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, raw| {
            let _ = tx.send(result.map_err(|_| INVALID).and_then(|_| decode(&raw)));
            Ok(())
        }));
        self.verify(stop, until)?;
        unsafe { self.view.web.ExecuteScript(script, &handler) }.map_err(|_| INVALID)?;
        let reply = receive_until(&rx, stop, until)?;
        self.verify(stop, until)?;
        reply
    }

    fn fetch(&self, url: &str, mode: &str, stop: &AtomicBool) -> Outcome<Value> {
        check(stop)?;
        let id = &self.nav.platform;
        if !matches!(mode, "courses" | "tasks") || !list_url(id, url) {
            return Err(BLOCKED);
        }
        let until = Instant::now() + Duration::from_secs(30);
        unsafe {
            self.view
                .web
                .Settings()
                .and_then(|s| s.SetAreDefaultScriptDialogsEnabled(false))
                .map_err(|_| INIT)?;
            self.nav.target.replace(url.to_owned());
            self.nav.load.set(Load::Waiting);
            self.view
                .web
                .Navigate(&HSTRING::from(url))
                .map_err(|_| NETWORK)?;
        }
        loop {
            match self.nav.load.get() {
                Load::Ready => break,
                Load::Failed(issue) => return Err(issue),
                Load::Waiting | Load::Loading(_) => pump(stop, until)?,
                Load::Login => return Err(LOGIN),
            }
        }

        let script = HSTRING::from(guarded(url, &script::script(id, mode)));
        let grace = Instant::now() + Duration::from_secs(4);
        let mut previous = None;
        loop {
            let value = self.scan(&script, stop, until)?;
            if let Some(page) = settled(value, &mut previous, Instant::now() < grace) {
                return Ok(page);
            }
            let next = Instant::now() + Duration::from_millis(300);
            while Instant::now() < next {
                pump(stop, until)?;
            }
        }
    }
}

fn guarded(url: &str, expression: &str) -> String {
    let href = Value::String(url.to_owned());
    let body = expression.trim_end().trim_end_matches(';');
    format!(
        r#"(() => {{
            if (location.href !== {href}) return null;
            if (document.readyState !== 'complete') return {{status:'pending'}};
            return (
{body}
            );
        }})()"#
    )
}

fn decode(raw: &str) -> Outcome<Value> {
    if raw.len() > MAX_JSON_BYTES {
        return Err("官网列表超过读取上限");
    }
    let value: Value = serde_json::from_str(raw).map_err(|_| INVALID)?;
    match value["status"].as_str() {
        Some("login") => Err(LOGIN),
        Some("blocked") => Err(BLOCKED),
        Some("ok" | "pending" | "unknown" | "limit") => Ok(value),
        _ => Err(INVALID),
    }
}

// NavigationCompleted can precede SPA rendering. Require two identical snapshots,
// including for an explicit empty list. The service validates the final schema.
fn settled(value: Value, previous: &mut Option<Value>, grace: bool) -> Option<Value> {
    match value["status"].as_str() {
        Some("pending") => *previous = None,
        Some("unknown") if grace => *previous = None,
        Some("ok") if previous.as_ref() != Some(&value) => *previous = Some(value),
        _ => return Some(value),
    }
    None
}

pub(crate) fn run(
    path: &Path,
    id: &str,
    job: Job,
    sel: &Selection,
    stop: &AtomicBool,
) -> Outcome<portal::Report> {
    check(stop)?;
    let home = portal::home(id).ok_or("未知平台")?;
    if job == Job::Clear {
        let view = View::new(path, stop)?;
        check(stop)?;
        view.clear(stop)?;
        return Ok(portal::Report::default());
    }
    if !list_url(id, home) {
        return Err(BLOCKED);
    }
    if job == Job::Login {
        Browser::open(path, id, stop)?.login(home, stop)?;
    }

    let mut reader = Browser::open(path, id, stop)?;
    // The service can continue past a course-level error. Authentication and
    // access restrictions stop the entire job, including further navigations.
    let mut gate: Outcome<()> = Ok(());
    let selection = (job == Job::Sync).then_some(sel);
    let report = portal::run(id, selection, &Local, |url, mode| {
        check(stop)?;
        gate?;
        // A fragment-only navigation may reuse the previous document and its DOM.
        let same_page = reader.nav.target.borrow().split('#').next() == url.split('#').next();
        if same_page {
            reader = Browser::open(path, id, stop)?;
        }
        let result = reader.fetch(url, mode, stop);
        if let Err(issue) = result {
            unsafe {
                let _ = reader.view.web.Stop();
            }
            if matches!(issue, LOGIN | BLOCKED | LIMIT | CANCEL) {
                gate = Err(issue);
            }
        }
        result
    });
    check(stop)?;
    gate?;
    report
}

#[cfg(test)]
mod replay;
#[cfg(test)]
mod tests;
