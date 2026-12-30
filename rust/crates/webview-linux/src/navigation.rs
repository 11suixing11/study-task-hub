//! Bind script results to a completed main resource and an exact URI. A URI
//! notification invalidates a preview even for a history change back to the same URL.
use glib::prelude::*;
use std::{cell::Cell, rc::Rc};
use study_task_app::{official, portal};
use study_webview_linux::Fault;
use webkit2gtk::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Login,
    Json,
    List,
    Study,
}

pub struct Navigation {
    pub mode: Mode,
    pub platform: String,
    pub target: String,
    pub generation: Cell<u64>,
    pub ready: Cell<bool>,
    pub closed: Cell<bool>,
    pub error: Cell<Option<Fault>>,
    requested: Cell<bool>,
    committed: Cell<bool>,
}

impl Navigation {
    pub fn new(mode: Mode, id: &str, target: &str) -> Rc<Self> {
        Rc::new(Self {
            mode,
            platform: id.into(),
            target: target.into(),
            generation: Cell::default(),
            ready: Cell::default(),
            closed: Cell::default(),
            error: Cell::default(),
            requested: Cell::default(),
            committed: Cell::default(),
        })
    }

    pub fn interactive(&self) -> bool {
        matches!(self.mode, Mode::Login | Mode::Study)
    }

    pub fn allowed(&self, uri: &str) -> bool {
        if self.platform == "demo" {
            return self.mode == Mode::Study && uri == "about:blank";
        }
        if !self.interactive() && uri != self.target {
            return false;
        }
        #[cfg(test)]
        if self.platform == "loopback" {
            return url::Url::parse(uri).is_ok_and(|u| {
                u.scheme() == "http" && u.host_str() == Some("127.0.0.1") && u.port().is_some()
            });
        }
        match self.mode {
            Mode::Login if self.platform == "pta" => {
                uri.starts_with("https://pintia.cn/")
                    || uri.starts_with("https://passport.pintia.cn/")
            }
            Mode::Login | Mode::Study => official(&self.platform, uri).is_ok(),
            Mode::Json => self.platform == "pta" && pta_route(uri),
            Mode::List => {
                portal::allowed(&self.platform, uri) && portal::browse(&self.platform, uri)
            }
        }
    }

    fn change(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
    }

    fn fail(&self, fault: Fault) {
        if self.error.get().is_none() {
            self.error.set(Some(fault));
        }
        self.ready.set(false);
    }

    fn wrong_target(&self, uri: &str) -> Fault {
        if self.mode == Mode::Json
            || (self.mode == Mode::List
                && official(&self.platform, uri).is_ok()
                && !portal::allowed(&self.platform, uri))
        {
            Fault::Login
        } else {
            Fault::Changed
        }
    }

    fn navigation(&self, decision: &PolicyDecision) -> Result<(), Fault> {
        self.change();
        let mut action = decision
            .downcast_ref::<NavigationPolicyDecision>()
            .and_then(|d| d.navigation_action())
            .ok_or(Fault::Blocked)?;
        let request = action.request().ok_or(Fault::Blocked)?;
        let uri = request.uri().ok_or(Fault::Blocked)?;
        let first = !self.requested.replace(true);
        if !self.allowed(&uri) || (!first && self.platform == "demo") {
            return Err(self.wrong_target(&uri));
        }
        if !self.interactive()
            && (!first || action.is_redirect() || request.http_method().as_deref() != Some("GET"))
        {
            return Err(self.wrong_target(&uri));
        }
        Ok(())
    }

    fn response(&self, decision: &PolicyDecision) -> Result<(), Fault> {
        let response = decision
            .downcast_ref::<ResponsePolicyDecision>()
            .ok_or(Fault::Blocked)?;
        if !response.is_main_frame_main_resource() {
            return Ok(());
        }
        let info = response.response().ok_or(Fault::Network)?;
        let uri = info.uri().ok_or(Fault::Network)?;
        if !self.allowed(&uri) {
            return Err(self.wrong_target(&uri));
        }
        if self.platform == "demo" {
            return Ok(());
        }
        match info.status_code() {
            200 => (),
            301..=303 | 307 | 308 | 401 => return Err(Fault::Login),
            403 if self.mode == Mode::Json => return Err(Fault::Denied),
            403 => return Err(Fault::Blocked),
            429 => return Err(Fault::Rate),
            _ => return Err(Fault::Network),
        }
        if self.mode == Mode::Json {
            if info.content_length() > study_webview_linux::MAX_JSON as u64 {
                return Err(Fault::Size);
            }
            if info.mime_type().as_deref() != Some("application/json") {
                return Err(Fault::Invalid);
            }
        } else if !response.is_mime_type_supported() {
            return Err(Fault::Invalid);
        }
        Ok(())
    }

    pub fn attach(self: &Rc<Self>, web: &WebView) {
        let nav = self.clone();
        web.connect_decide_policy(move |_, decision, kind| {
            let result = match kind {
                PolicyDecisionType::NavigationAction => nav.navigation(decision),
                PolicyDecisionType::Response => nav.response(decision),
                _ => {
                    decision.ignore();
                    return true;
                }
            };
            if let Err(issue) = result {
                if !nav.interactive() || !nav.ready.get() {
                    nav.fail(issue);
                }
                decision.ignore();
            } else {
                decision.use_();
            }
            true
        });
        let nav = self.clone();
        web.connect_uri_notify(move |web| {
            nav.change();
            if !nav.interactive() && nav.ready.get() {
                nav.fail(Fault::Changed);
            } else if let Some(uri) = web.uri()
                && !uri.is_empty()
                && !nav.allowed(&uri)
            {
                nav.fail(nav.wrong_target(&uri));
            }
        });
        let nav = self.clone();
        web.connect_load_changed(move |web, event| match event {
            LoadEvent::Started => {
                nav.change();
                nav.ready.set(false);
                nav.committed.set(false);
            }
            LoadEvent::Redirected if !nav.interactive() => nav.fail(Fault::Login),
            LoadEvent::Committed => {
                nav.change();
                nav.committed.set(true);
            }
            LoadEvent::Finished if nav.error.get().is_none() && nav.committed.get() => {
                if web.uri().as_deref().is_some_and(|uri| nav.allowed(uri)) {
                    nav.ready.set(true);
                } else {
                    nav.fail(Fault::Changed);
                }
            }
            _ => (),
        });
        let nav = self.clone();
        web.connect_load_failed(move |_, _, _, _| {
            nav.fail(Fault::Network);
            true
        });
        let nav = self.clone();
        web.connect_web_process_terminated(move |_, _| {
            nav.fail(Fault::Network);
            nav.closed.set(true);
        });
        let nav = self.clone();
        web.connect_close(move |_| nav.closed.set(true));
    }
}

/// Exact GET surface emitted by app-service::pta. Never take an arbitrary API URL.
pub fn pta_route(uri: &str) -> bool {
    if uri == "https://passport.pintia.cn/api/u/current" {
        return true;
    }
    let Some(route) = uri.strip_prefix("https://pintia.cn/api/") else {
        return false;
    };
    let numeric = |s: &str| {
        !s.is_empty()
            && s.len() <= 24
            && !s.starts_with('0')
            && s.bytes().all(|b| b.is_ascii_digit())
    };
    if let Some(id) = route
        .strip_prefix("problem-sets/")
        .and_then(|s| s.strip_suffix("/exams"))
    {
        return numeric(id);
    }
    let Some((path, query)) = route.split_once('?') else {
        return false;
    };
    let (query, suffix) = match path {
        "user-groups/member-visible" => (query, "&limit=12"),
        "problem-sets" => {
            let Some(rest) =
                query.strip_prefix("filter=%7B%22userGroupMemberJoinType%22%3A%22CLASS%22%7D&")
            else {
                return false;
            };
            (rest, "&limit=30&orderBy=END_AT&asc=false")
        }
        p if p
            .strip_prefix("problem-sets/user-groups/")
            .is_some_and(numeric) =>
        {
            (query, "&limit=20&orderBy=END_AT")
        }
        _ => return false,
    };
    query
        .strip_prefix("page=")
        .and_then(|s| s.strip_suffix(suffix))
        .is_some_and(|page| page == "0" || (page.len() <= 2 && numeric(page)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_exact_and_platform_bound() {
        for uri in [
            "https://passport.pintia.cn/api/u/current",
            "https://pintia.cn/api/user-groups/member-visible?page=0&limit=12",
            "https://pintia.cn/api/problem-sets?filter=%7B%22userGroupMemberJoinType%22%3A%22CLASS%22%7D&page=9&limit=30&orderBy=END_AT&asc=false",
            "https://pintia.cn/api/problem-sets/user-groups/42?page=99&limit=20&orderBy=END_AT",
            "https://pintia.cn/api/problem-sets/42/exams",
        ] {
            assert!(pta_route(uri));
            assert!(!pta_route(&format!("{uri}#next")));
            assert!(!pta_route(&format!("{uri}&submit=1")));
            assert!(!pta_route(&uri.replace("pintia.cn", "pintia.cn.invalid")));
        }
        for id in study_task_store::PORTALS {
            let home = portal::home(id).unwrap();
            let list = Navigation::new(Mode::List, id, home);
            assert!(list.allowed(home));
            assert!(!list.allowed(&format!("{home}#changed")));
            assert!(!Navigation::new(Mode::Study, id, home).allowed("file:///tmp/demo"));
        }
    }
}
