use super::navigation::{Mode, Navigation};
use gtk::{gdk::WindowState, prelude::*};
use javascriptcore::ValueExt as _;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use study_webview_linux::{Document, Fault, MAX_JSON, MAX_STUDY, Reply};
use webkit2gtk::{SettingsExt, *};

const DEMO: &str = include_str!("../../desktop/src/study/demo.html");

pub fn pump() {
    let ctx = glib::MainContext::default();
    // Bound each dispatch batch, even when the page continuously queues events.
    for _ in 0..32 {
        if !ctx.iteration(false) {
            break;
        }
    }
}

pub fn wait<T>(until: Instant, check: impl Fn() -> Result<Option<T>, Fault>) -> Result<T, Fault> {
    loop {
        pump();
        if Instant::now() >= until {
            return Err(Fault::Network);
        }
        if let Some(value) = check()? {
            return Ok(value);
        }
        thread::sleep(Duration::from_millis(6));
    }
}

pub struct View {
    nav: Rc<Navigation>,
    window: gtk::Window,
    web: WebView,
    user_closed: Rc<Cell<bool>>,
}

impl View {
    pub fn new(
        context: &WebContext,
        platform: &str,
        mode: Mode,
        target: &str,
    ) -> Result<Self, Fault> {
        let nav = Navigation::new(mode, platform, target);
        if !nav.allowed(target) {
            return Err(Fault::Blocked);
        }
        let web = WebView::with_context(context);
        let settings = WebViewExt::settings(&web).ok_or(Fault::Init)?;
        settings.set_enable_javascript(mode != Mode::Json);
        settings.set_enable_developer_extras(false);
        settings.set_enable_write_console_messages_to_stdout(false);
        settings.set_javascript_can_open_windows_automatically(false);
        settings.set_javascript_can_access_clipboard(false);
        settings.set_allow_file_access_from_file_urls(false);
        settings.set_allow_universal_access_from_file_urls(false);
        if !nav.interactive() {
            settings.set_enable_media(false);
            web.connect_script_dialog(|_, _| true);
            web.connect_authenticate(|_, request| {
                request.cancel();
                true
            });
        }
        web.connect_context_menu(|_, _, _, _| true);
        web.connect_permission_request(|_, request| {
            request.deny();
            true
        });
        web.connect_show_notification(|_, _| true);
        web.connect_run_file_chooser(|_, request| {
            request.cancel();
            true
        });
        nav.attach(&web);

        let window = if nav.interactive() {
            gtk::Window::new(gtk::WindowType::Toplevel)
        } else {
            // Give CSS and getClientRects a real layout without a desktop window.
            gtk::OffscreenWindow::new().upcast()
        };
        let name = study_task_domain::platform_name(platform);
        let title = match mode {
            Mode::Login => format!("{name} 官方登录 · 本人登录后关闭窗口以读取课程"),
            Mode::Study if platform == "demo" => "学习助手 · 离线示例".into(),
            Mode::Study => format!("学习助手 · {name} · 登录验证由本人完成"),
            _ => "读取课程和任务列表".into(),
        };
        window.set_title(&title);
        window.set_default_size(1050, 780);
        window.add(&web);
        let user_closed = Rc::new(Cell::new(false));
        let closing = user_closed.clone();
        let state = nav.clone();
        window.connect_delete_event(move |_, _| {
            closing.set(true);
            state.closed.set(true);
            glib::Propagation::Proceed
        });
        let state = nav.clone();
        window.connect_destroy(move |_| state.closed.set(true));
        window.show_all();
        if nav.interactive() {
            window.present();
        }
        Ok(Self {
            nav,
            window,
            web,
            user_closed,
        })
    }

    pub fn start(&self) -> Result<(), Fault> {
        let target = &self.nav.target;
        if self.nav.platform == "demo" {
            self.web.load_html(DEMO, Some("about:blank"));
        } else if self.nav.mode == Mode::Json {
            let request = URIRequest::new(target);
            let headers = request.http_headers().ok_or(Fault::Network)?;
            headers.replace("Accept", "application/json");
            headers.replace("Cache-Control", "no-cache");
            self.web.load_request(&request);
        } else {
            self.web.load_uri(target);
        }
        Ok(())
    }

    pub fn closed(&self) -> bool {
        self.nav.closed.get()
    }

    fn check(&self) -> Result<(), Fault> {
        if let Some(issue) = self.nav.error.get() {
            return Err(issue);
        }
        if self.closed() {
            return Err(Fault::Cancel);
        }
        Ok(())
    }

    pub fn login(&self, until: Instant) -> Reply {
        wait(until, || {
            if self.user_closed.get() && self.nav.error.get().is_none() {
                return Ok(Some(Value::Null));
            }
            self.check()?;
            Ok(None)
        })
    }

    fn visible(&self) -> Result<(), Fault> {
        self.check()?;
        if self.nav.interactive()
            && (!self.window.is_mapped()
                || !self.web.is_drawable()
                || self.window.window().is_none_or(|w| {
                    w.state()
                        .intersects(WindowState::ICONIFIED | WindowState::WITHDRAWN)
                }))
        {
            return Err(Fault::Hidden);
        }
        Ok(())
    }

    fn document(&self) -> Result<Document, Fault> {
        self.visible()?;
        if !self.nav.ready.get() || self.web.is_loading() {
            return Err(Fault::Changed);
        }
        let source = self.web.uri().ok_or(Fault::Changed)?.to_string();
        if !self.nav.allowed(&source) {
            return Err(Fault::Changed);
        }
        Ok(Document {
            source,
            generation: self.nav.generation.get(),
        })
    }

    pub fn ready(&self, until: Instant) -> Result<Document, Fault> {
        wait(until, || {
            self.check()?;
            if self.nav.ready.get() && !self.web.is_loading() {
                self.document().map(Some)
            } else {
                Ok(None)
            }
        })
    }

    pub fn get(&self, until: Instant) -> Reply {
        let before = self.ready(until)?;
        let resource = self.web.main_resource().ok_or(Fault::Network)?;
        let response = resource.response().ok_or(Fault::Network)?;
        if response.uri().as_deref() != Some(before.source.as_str())
            || response.status_code() != 200
            || response.mime_type().as_deref() != Some("application/json")
        {
            return Err(Fault::Invalid);
        }
        let (tx, rx) = mpsc::sync_channel(1);
        WebResourceExt::data(&resource, gio::Cancellable::NONE, move |data| {
            let _ = tx.send(data.map_err(|_| Fault::Network));
        });
        let bytes = wait(until, || {
            if self.document()? != before {
                return Err(Fault::Changed);
            }
            Ok(rx.try_recv().ok())
        })??;
        if bytes.len() > MAX_JSON {
            return Err(Fault::Size);
        }
        serde_json::from_slice(&bytes).map_err(|_| Fault::Invalid)
    }

    fn evaluate(&self, before: &Document, expression: &str, until: Instant, op: &str) -> Reply {
        pump();
        if self.document()? != *before {
            return Err(Fault::Changed);
        }
        let study = self.nav.mode == Mode::Study;
        let max = if study { MAX_STUDY } else { MAX_JSON };
        let href = json!(before.source);
        // A same-URL reload could replace the JS global after the native check
        // but before dispatch. Keep the binding in the isolated world as well.
        let generation = before.generation;
        let action = json!(op);
        let script = format!(
            r#"(() => {{
            'use strict';
            if (location.href !== {href} || document.readyState !== 'complete' ||
                ({study} && document.visibilityState !== 'visible')) return null;
            const operation = {action};
            if (operation === 'fill' || operation === 'submit') {{
                if (globalThis.studyDocument !== document || globalThis.studyGeneration !== {generation}
                    || (operation === 'submit' && !globalThis.studyFilled)) return null;
                globalThis.studyDocument = null;
            }}
            const response = ({expression});
            if ((operation === 'scan' && response?.status === 'scanned')
                || (operation === 'fill' && response?.status === 'filled')) {{
                globalThis.studyDocument = document;
                globalThis.studyGeneration = {generation};
                globalThis.studyFilled = operation === 'fill';
            }}
            const result = JSON.stringify(response);
            return typeof result === 'string' && result.length <= {max} ? result : '';
        }})()"#
        );
        let (tx, rx) = mpsc::sync_channel(1);
        // A named world keeps page-defined JS globals away from the trusted scripts.
        self.web.evaluate_javascript(
            &script,
            Some("StudyTaskHub"),
            None,
            gio::Cancellable::NONE,
            move |value| {
                let _ = tx.send(value.map_err(|_| Fault::Script).and_then(|v| {
                    if !v.is_string() {
                        return Err(Fault::Changed);
                    }
                    let raw = v.to_str();
                    if raw.is_empty() || raw.len() > max {
                        return Err(Fault::Size);
                    }
                    serde_json::from_str::<Value>(&raw).map_err(|_| Fault::Script)
                }));
            },
        );
        let value = wait(until, || {
            self.visible()?;
            Ok(rx.try_recv().ok())
        })??;
        let transition = matches!(
            (op, value["status"].as_str()),
            ("submit", Some("sent")) | ("tick", Some("next"))
        );
        if !transition && self.document()? != *before {
            return Err(Fault::Changed);
        }
        Ok(value)
    }

    pub fn execute(&self, doc: &Document, op: &str, script: &str, until: Instant) -> Reply {
        if !matches!(
            op,
            "scan" | "fill" | "submit" | "play" | "pause" | "tick" | "receipt"
        ) || script.contains('\0')
            || script.len() > MAX_JSON
        {
            return Err(Fault::Script);
        }
        self.evaluate(doc, script, until, op)
    }

    pub fn list(&self, script: &str, until: Instant) -> Reply {
        let before = self.ready(until)?;
        let grace = Instant::now() + Duration::from_secs(4);
        let mut previous = None;
        loop {
            let value = self.evaluate(&before, script, until, "list")?;
            match value["status"].as_str() {
                Some("login") => return Err(Fault::Login),
                Some("blocked") => return Err(Fault::Blocked),
                Some("pending") => previous = None,
                Some("unknown") if Instant::now() < grace => previous = None,
                Some("ok") if previous.as_ref() != Some(&value) => previous = Some(value),
                Some("ok" | "unknown" | "limit") => return Ok(value),
                _ => return Err(Fault::Invalid),
            }
            let next = Instant::now() + Duration::from_millis(300);
            wait(until, || {
                if self.document()? != before {
                    return Err(Fault::Changed);
                }
                Ok((Instant::now() >= next).then_some(()))
            })?;
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.web.stop_loading();
        self.window.hide();
        // SAFETY: last use of this GTK toplevel and its child. Signal closures
        // only own navigation flags; they hold no references to the window.
        unsafe {
            self.window.destroy();
        }
    }
}
