#[path = "../../desktop/src/browser/portal/script.rs"]
mod script;

use super::{
    navigation::Mode,
    profile::Profile,
    view::{View, wait},
};
use serde_json::Value;
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use study_task_app::portal;
use study_webview_linux::{Fault, Purpose, Reply, Request};
use webkit2gtk::{WebsiteDataManagerExtManual, WebsiteDataTypes};

const PTA_LOGIN: &str =
    "https://pintia.cn/auth/login?redirect=https%3A%2F%2Fpintia.cn%2Fcourse-class";

pub struct Session {
    view: Option<View>,
    profile: Profile,
    platform: String,
    purpose: Purpose,
}

impl Session {
    pub fn new(path: &Path, id: &str, purpose: Purpose) -> Result<Self, Fault> {
        let known = id == "pta"
            || portal::home(id).is_some()
            || (purpose == Purpose::Classroom && matches!(id, "demo" | "uai" | "fif"));
        #[cfg(test)]
        let known = known || id == "loopback";
        if !known {
            return Err(Fault::Blocked);
        }
        Ok(Self {
            profile: Profile::open(path, id, purpose)?,
            platform: id.into(),
            purpose,
            view: None,
        })
    }

    pub fn closed(&self) -> bool {
        self.view.as_ref().is_some_and(View::closed)
    }

    fn load(&self, mode: Mode, url: &str) -> Result<View, Fault> {
        // A fresh WebView for each metadata request precludes reusing a DOM
        // for fragment-only transitions. The site context stays alive.
        let view = View::new(&self.profile.context, &self.platform, mode, url)?;
        view.start()?;
        Ok(view)
    }

    pub fn handle(&mut self, request: Request) -> Reply {
        let until = Instant::now() + Duration::from_secs(25);
        if self.purpose == Purpose::Metadata {
            return match request {
                Request::Clear => {
                    let (tx, rx) = mpsc::sync_channel(1);
                    self.profile.manager.clear(
                        WebsiteDataTypes::all(),
                        glib::TimeSpan(0),
                        gio::Cancellable::NONE,
                        move |result| {
                            let _ = tx.send(result.map_err(|_| Fault::Profile));
                        },
                    );
                    wait(until, || Ok(rx.try_recv().ok()))??;
                    Ok(Value::Null)
                }
                Request::Login => {
                    let url = if self.platform == "pta" {
                        PTA_LOGIN
                    } else {
                        portal::home(&self.platform).ok_or(Fault::Blocked)?
                    };
                    self.load(Mode::Login, url)?
                        .login(Instant::now() + Duration::from_secs(900))
                }
                Request::Get(url) => self.load(Mode::Json, &url)?.get(until),
                Request::List { url, mode } if matches!(mode.as_str(), "courses" | "tasks") => {
                    let until = Instant::now() + Duration::from_secs(30);
                    let script = script::script(&self.platform, &mode);
                    #[cfg(test)]
                    let script = if self.platform == "loopback" {
                        script::script("chaoxing", &mode)
                            .replace("url:location.href", "url:'https://i.chaoxing.com/'")
                    } else {
                        script
                    };
                    self.load(Mode::List, &url)?.list(&script, until)
                }
                _ => Err(Fault::Blocked),
            };
        }
        match request {
            Request::Open(url) if self.view.is_none() => {
                let target = match (self.platform.as_str(), url.as_deref()) {
                    ("demo", None) => "about:blank",
                    ("demo", _) | (_, None) => return Err(Fault::Blocked),
                    (_, Some(target)) => target,
                };
                let view = self.load(Mode::Study, target)?;
                view.ready(until)?;
                self.view = Some(view);
                Ok(Value::Null)
            }
            Request::Snapshot => {
                let doc = self.view.as_ref().ok_or(Fault::Changed)?.ready(until)?;
                serde_json::to_value(doc).map_err(|_| Fault::Invalid)
            }
            Request::Execute {
                document,
                op,
                script,
            } => self
                .view
                .as_ref()
                .ok_or(Fault::Changed)?
                .execute(&document, &op, &script, until),
            _ => Err(Fault::Blocked),
        }
    }
}
