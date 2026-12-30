//! WebView policy and the single-flight transport. Only the Activity talks JNI.
//! A JavaScript document never receives a handle to the Activity or this transport.
#[cfg(target_os = "android")]
use std::{path::Path, time::Duration};
#[cfg(any(target_os = "android", test))]
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicI64, Ordering},
        mpsc::{self, SyncSender},
    },
    time::Instant,
};
use study_task_app::portal;
#[cfg(any(target_os = "android", test))]
use study_task_app::{
    official,
    pta::{CANCEL, DENIED, LIMIT, LOGIN, NETWORK},
};

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::{attach, database, destroyed, detach, notify, protect};

pub type Outcome<T> = Result<T, &'static str>;
pub const INIT: &str = "无法打开独立的 Android WebView，请检查系统 WebView 版本";
pub const CHANGED: &str = "页面已变化，请重新核对";
pub const BLOCKED: &str = "页面访问受限";
pub const MAX_JSON: usize = 4 * 1024 * 1024;
pub const MAX_STUDY: usize = 512 * 1024;
pub const DEMO_URL: &str = "https://study-task-demo.invalid/";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Action {
    Login = 1,
    List = 2,
    Json = 3,
    Study = 4,
    Clear = 5,
    Inspect = 6,
    Evaluate = 7,
    Confirm = 8,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct Document {
    pub source: String,
    pub generation: i64,
}
pub struct Reply {
    pub document: Document,
    pub body: String,
}

pub fn list_url(platform: &str, source: &str) -> bool {
    portal::allowed(platform, source) && portal::browse(platform, source)
}

#[cfg(any(target_os = "android", test))]
fn allowed(action: Action, platform: &str, target: &str, source: &str) -> bool {
    if platform == "demo" {
        return action == Action::Study && source == DEMO_URL;
    }
    if official(platform, source).is_err() {
        return false;
    }
    match action {
        Action::Login if platform == "pta" => {
            source.starts_with("https://pintia.cn/")
                || source.starts_with("https://passport.pintia.cn/")
        }
        Action::Login | Action::Study => true,
        Action::List => source == target && list_url(platform, source),
        Action::Json => {
            platform == "pta"
                && source == target
                && (source == "https://passport.pintia.cn/api/u/current"
                    || source.starts_with("https://pintia.cn/api/"))
        }
        _ => false,
    }
}

// A partial answer set may be filled, but it never authorizes submission.
// Review scans consume the old binding, including on failure.
#[derive(Default)]
pub struct Review {
    snapshot: Option<(Document, serde_json::Value)>,
    filled: Option<(Document, serde_json::Value)>,
    attempted: bool,
    complete: bool,
}

impl Review {
    pub fn begin(&mut self, cmd: &serde_json::Value, here: &Document) -> Outcome<()> {
        let op = cmd["op"].as_str().ok_or(CHANGED)?;
        match op {
            "tick" | "play" | "pause" | "receipt" => return Ok(()),
            "scan" | "fill" | "submit" if !self.attempted => {}
            _ => return Err(CHANGED),
        }
        let prior = self.snapshot.take();
        let filled = self.filled.take();
        self.complete = prior
            .as_ref()
            .is_some_and(|(_, page)| page["complete"] == true);
        match op {
            "scan" if prior.is_none() && cmd["review"] != true => Ok(()),
            "scan" if prior.as_ref().is_some_and(|(doc, _)| doc == here) => Ok(()),
            "fill"
                if prior.is_some_and(|(doc, page)| {
                    &doc == here
                        && page["questions"] == cmd["expected"]
                        && page["questions"].as_array().is_some_and(|q| !q.is_empty())
                        && (cmd["requireComplete"] != true || page["complete"] == true)
                }) =>
            {
                Ok(())
            }
            "submit"
                if filled.is_some_and(|(doc, fill)| {
                    &doc == here
                        && fill["expected"] == cmd["expected"]
                        && fill["answers"] == cmd["answers"]
                }) =>
            {
                self.attempted = true;
                Ok(())
            }
            _ => Err(CHANGED),
        }
    }

    pub fn finish(&mut self, cmd: &serde_json::Value, here: Document, reply: &serde_json::Value) {
        match (cmd["op"].as_str(), reply["status"].as_str()) {
            (Some("scan"), Some("scanned")) => self.snapshot = Some((here, reply.clone())),
            (Some("fill"), Some("filled")) => {
                let questions = &cmd["expected"];
                let Some(q) = questions.as_array() else {
                    return;
                };
                // Preserve a document binding for the worker's next review scan.
                self.snapshot = Some((here.clone(), serde_json::json!({"questions":questions})));
                if self.complete
                    && !q.is_empty()
                    && reply["count"].as_u64() == Some(q.len() as u64)
                    && cmd["answers"].as_array().is_some_and(|a| {
                        a.len() == q.len()
                            && a.iter().all(|v| {
                                v.as_array().is_some_and(|x| {
                                    !x.is_empty()
                                        && x.iter().all(|s| {
                                            s.as_str().is_some_and(|s| !s.trim().is_empty())
                                        })
                                })
                            })
                    })
                {
                    self.filled = Some((here, cmd.clone()));
                }
            }
            _ => {}
        }
    }
}

#[cfg(any(target_os = "android", test))]
struct Pending {
    ticket: i64,
    until: Instant,
    tx: SyncSender<Outcome<Reply>>,
}

#[cfg(any(target_os = "android", test))]
struct Session {
    id: i64,
    platform: String,
    mode: Action,
    target: String,
    pending: Option<Pending>,
}

#[cfg(any(target_os = "android", test))]
impl Session {
    fn accepts(&self, sid: i64, ticket: i64) -> bool {
        self.id == sid
            && self
                .pending
                .as_ref()
                .is_some_and(|p| p.ticket == ticket && Instant::now() < p.until)
    }
    fn take(&mut self, sid: i64, ticket: i64) -> Option<Pending> {
        if self.accepts(sid, ticket) {
            self.pending.take()
        } else {
            None
        }
    }
    fn allows(&self, source: &str) -> bool {
        allowed(self.mode, &self.platform, &self.target, source)
    }
}

#[cfg(any(target_os = "android", test))]
static ACTIVE: Mutex<Option<Session>> = Mutex::new(None);
#[cfg(any(target_os = "android", test))]
static NEXT: AtomicI64 = AtomicI64::new(1);
#[cfg(any(target_os = "android", test))]
static FOREGROUND: AtomicBool = AtomicBool::new(false);

#[cfg(any(target_os = "android", test))]
#[allow(deprecated)] // fetch_update is also available on Rust 1.95.
fn next_id() -> Outcome<i64> {
    NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| INIT)
}

#[cfg(any(target_os = "android", test))]
fn stop_session(sid: i64) {
    if let Ok(mut slot) = ACTIVE.lock()
        && slot.as_ref().is_some_and(|s| s.id == sid || sid == 0)
    {
        *slot = None; // disconnect any waiter, invalidate every outstanding UI callback
    }
}

#[cfg(any(target_os = "android", test))]
fn failure(code: i32) -> &'static str {
    match code {
        401 | 301..=303 | 307 | 308 => LOGIN,
        403 => DENIED,
        429 => LIMIT,
        -1 => CANCEL,
        -2 => CHANGED,
        -3 => BLOCKED,
        -4 => INIT,
        -5 => "页面返回内容超过上限",
        _ => NETWORK,
    }
}

#[cfg(any(target_os = "android", test))]
pub fn check_stop(stop: &AtomicBool) -> Outcome<()> {
    if stop.load(Ordering::Acquire) || !FOREGROUND.load(Ordering::Acquire) {
        Err(CANCEL)
    } else {
        Ok(())
    }
}

#[cfg(target_os = "android")]
pub struct View {
    id: i64,
    platform: String,
}

#[cfg(target_os = "android")]
impl View {
    pub fn new(path: &Path, platform: &str, mode: Action, stop: &AtomicBool) -> Outcome<Self> {
        check_stop(stop)?;
        let root = database().ok_or(INIT)?.parent().ok_or(INIT)?;
        let expected = match mode {
            Action::Study => root.join("study-profiles").join(platform),
            _ if platform == "pta" => root.join("webview-profile-pta"),
            _ if portal::home(platform).is_some() => root.join("sync-profiles").join(platform),
            _ => return Err(BLOCKED),
        };
        if platform != "demo" && (expected != path || path.is_symlink()) {
            return Err(BLOCKED);
        }
        let id = next_id()?;
        let mut slot = ACTIVE.lock().map_err(|_| INIT)?;
        check_stop(stop)?;
        if slot.is_some() {
            return Err("请先关闭当前官网窗口，稍后再试");
        }
        *slot = Some(Session {
            id,
            platform: platform.into(),
            mode,
            target: String::new(),
            pending: None,
        });
        Ok(Self {
            id,
            platform: platform.into(),
        })
    }

    pub fn check(&self, stop: &AtomicBool) -> Outcome<()> {
        check_stop(stop)?;
        if ACTIVE
            .lock()
            .map_err(|_| INIT)?
            .as_ref()
            .is_none_or(|s| s.id != self.id)
        {
            return Err(CANCEL);
        }
        Ok(())
    }

    pub fn request(
        &self,
        action: Action,
        source: &str,
        generation: i64,
        body: &str,
        stop: &AtomicBool,
        until: Instant,
    ) -> Outcome<Reply> {
        self.check(stop)?;
        if Instant::now() >= until || body.len() > MAX_JSON {
            return Err(NETWORK);
        }
        let ticket = next_id()?;
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut slot = ACTIVE.lock().map_err(|_| INIT)?;
            let s = slot.as_mut().filter(|s| s.id == self.id).ok_or(CANCEL)?;
            match action {
                Action::Inspect if s.mode == Action::Study => {}
                Action::Evaluate | Action::Confirm
                    if generation > 0
                        && s.allows(source)
                        && (action == Action::Evaluate || s.mode == Action::Study) => {}
                Action::Clear if s.mode == Action::Clear => {}
                a if a == s.mode && allowed(a, &s.platform, source, source) => {
                    s.target = source.into()
                }
                _ => return Err(BLOCKED),
            }
            if s.pending.is_some() {
                return Err(INIT);
            }
            s.pending = Some(Pending { ticket, until, tx });
        }
        // No locks across JNI. Close the entire session on timeout. An action
        // that may already have reached the renderer must never be retried.
        let outcome = (|| {
            check_stop(stop)?;
            android::post(self, ticket, action, source, generation, body)?;
            loop {
                self.check(stop)?;
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(NETWORK);
                }
                match rx.recv_timeout(left.min(Duration::from_millis(20))) {
                    Ok(result) => {
                        self.check(stop)?;
                        let reply = result?;
                        if generation > 0
                            && (generation != reply.document.generation
                                || source != reply.document.source)
                        {
                            return Err(CHANGED);
                        }
                        return Ok(reply);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Err(CANCEL),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        })();
        if outcome.is_err() {
            self.close();
        }
        outcome
    }

    fn close(&self) {
        stop_session(self.id);
        android::close(self.id);
    }
}

#[cfg(target_os = "android")]
impl Drop for View {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests;
