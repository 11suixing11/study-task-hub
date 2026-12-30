//! The study worker owns this window and all its WebView2 callbacks on one STA.
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use study_task_app as app;

const ADDRESS: &str = "请使用所选平台的官方页面";
const CHANGED: &str = "页面已变化，请重新扫描";
const HIDDEN: &str = "请先恢复学习窗口";
const SCRIPT: &str = "无法读取学习页面的操作结果";
const UNAVAILABLE: &str = "学习窗口暂时无响应";
const TICK_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_RESULT: usize = 512 * 1024;
const DEMO: &str = include_str!("../study/demo.html");

fn allowed(platform: &str, source: &str) -> bool {
    match platform {
        "demo" => source == "about:blank",
        _ => app::official(platform, source).is_ok(),
    }
}

fn title(platform: &str) -> String {
    if platform == "demo" {
        return "学习助手 · 离线示例".into();
    }
    let name = study_task_domain::platform_name(platform);
    format!("学习助手 · {name} · 需要本人登录")
}

// Compare the exact embedded bytes without decoding an untrusted data URI.
fn demo_base64() -> impl Iterator<Item = u8> {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    DEMO.as_bytes().chunks(3).flat_map(|chunk| {
        let mut bytes = [0; 4];
        bytes[1..=chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes(bytes);
        let mut encoded = [b'='; 4];
        for (i, digit) in encoded[..=chunk.len()].iter_mut().enumerate() {
            *digit = ABC[((bits >> (18 - 6 * i)) & 63) as usize];
        }
        encoded
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Load {
    #[default]
    AwaitingStart,
    Loading(u64),
    Ready,
    Failed,
}

#[derive(Default)]
struct Navigation {
    generation: Cell<u64>,
    load: Cell<Load>,
    demo_once: Cell<bool>,
}

impl Navigation {
    fn changed(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
    }

    fn permits_start(&self, platform: &str, uri: &str) -> bool {
        // NavigateToString reports a data URI only at NavigationStarting.
        // Consume the request even when the first event is unexpected.
        let requested = self.demo_once.take();
        if platform != "demo" {
            return allowed(platform, uri);
        }
        requested
            && (uri == "about:blank"
                || uri.split_once(',').is_some_and(|(header, body)| {
                    header.eq_ignore_ascii_case("data:text/html;charset=utf-8;base64")
                        && body.bytes().eq(demo_base64())
                }))
    }

    fn started(&self, id: u64) {
        self.load.set(Load::Loading(id));
    }

    fn rejected(&self) {
        if self.load.get() == Load::AwaitingStart {
            self.load.set(Load::Failed);
        }
    }

    fn completed(&self, id: u64, success: bool) {
        // An older request can finish after its replacement has started.
        if self.load.get() == Load::Loading(id) {
            self.load
                .set(if success { Load::Ready } else { Load::Failed });
        }
    }
}

#[derive(PartialEq)]
struct Document {
    source: String,
    generation: u64,
}

// A normal tick belongs to the document where playback was started. Only a
// confirmed chapter click allows the next player to bind another document.
#[derive(Default)]
enum MediaPage {
    #[default]
    Idle,
    Playing(Document),
    Switching,
}

impl MediaPage {
    fn check(&self, switching: bool, generation: u64, load: Load) -> Outcome<()> {
        match (self, switching, load) {
            (Self::Playing(doc), false, Load::Ready) if doc.generation == generation => Ok(()),
            (Self::Switching, true, Load::Ready) => Ok(()),
            (Self::Switching, true, Load::Loading(_)) => Err(UNAVAILABLE),
            _ => Err(CHANGED),
        }
    }

    fn observe(&mut self, status: &str, before: Document) {
        *self = match status {
            "next" => Self::Switching,
            "starting" | "missing" | "ended" if matches!(self, Self::Switching) => return,
            "playing" | "starting" => Self::Playing(before),
            _ => Self::Idle,
        };
    }
}

fn poll_tick(
    check: impl Fn() -> Outcome<()>,
    execute: impl FnOnce() -> Outcome<Value>,
) -> Outcome<Value> {
    match check().and_then(|_| execute()) {
        // Close and navigation events can arrive while pumping the STA. Never
        // turn either into a retry just because the script reply was lost.
        Err(error @ (UNAVAILABLE | HIDDEN | CHANGED)) => match check() {
            // Only a previously acknowledged chapter may have started loading
            // between the document checks on either side of the STA pump.
            Ok(()) if error == CHANGED => Err(CHANGED),
            Ok(()) | Err(UNAVAILABLE) => Ok(serde_json::json!({"status":"unavailable"})),
            Err(e) => Err(e),
        },
        result => result,
    }
}

#[derive(Default)]
struct Preview(Cell<Option<Document>>);

impl Preview {
    fn begin(&self, op: &str, review: bool, here: &Document) -> Outcome<()> {
        match op {
            "play" | "pause" | "tick" | "receipt" => return Ok(()),
            "scan" | "fill" | "submit" => {}
            _ => return Err("不支持此学习操作"),
        }
        // Engine also sends a plain scan before filling or submitting. A scan
        // with review=true additionally requires a previously bound document.
        let prior = self.0.take();
        if (op == "scan" && !review && prior.is_none()) || prior.as_ref() == Some(here) {
            Ok(())
        } else {
            Err(CHANGED)
        }
    }

    fn finish(
        &self,
        op: &str,
        status: &str,
        before: Document,
        current: impl FnOnce() -> Outcome<Document>,
    ) -> Outcome<()> {
        // A click can navigate immediately. "sent" never confers a receipt.
        if !matches!(op, "scan" | "fill" | "submit") || (op == "submit" && status == "sent") {
            return Ok(());
        }
        if current()? != before {
            return Err(CHANGED);
        }
        if matches!((op, status), ("scan", "scanned") | ("fill", "filled")) {
            self.0.set(Some(before));
        }
        Ok(())
    }
}

pub(crate) struct Page {
    view: View,
    platform: String,
    navigation: Rc<Navigation>,
    preview: Preview,
    media: RefCell<MediaPage>,
}

impl Page {
    pub(crate) fn open(
        path: &Path,
        platform: &str,
        url: Option<&str>,
        stop: &AtomicBool,
    ) -> Outcome<Self> {
        match (platform, url) {
            ("demo", None) => {}
            ("demo", Some(_)) | (_, None) => return Err(ADDRESS),
            (_, Some(address)) => app::official(platform, address).map_err(|_| ADDRESS)?,
        }
        if stop.load(Ordering::Relaxed) {
            return Err(CANCEL);
        }
        let page = Self {
            view: View::new(path, stop)?,
            platform: platform.to_owned(),
            navigation: Rc::default(),
            preview: Preview::default(),
            media: RefCell::default(),
        };
        page.configure().map_err(|_| INIT)?;
        if stop.load(Ordering::Relaxed) {
            return Err(CANCEL);
        }
        unsafe {
            let _ = ShowWindow(page.view.window.0, SW_SHOW);
        }
        if let Some(target) = url {
            unsafe { page.view.web.Navigate(&HSTRING::from(target)) }.map_err(|_| INIT)?;
        } else {
            page.load_demo()?;
        }
        // Navigate and NavigateToString can return before NavigationStarting.
        // Keep pumping the STA until this document has actually completed.
        page.wait_loaded(stop)?;
        page.document(stop)?;
        Ok(page)
    }

    fn wait_loaded(&self, stop: &AtomicBool) -> Outcome<()> {
        let until = Instant::now() + Duration::from_secs(25);
        loop {
            self.check_open(stop)?;
            match self.navigation.load.get() {
                Load::Ready => return Ok(()),
                Load::Failed => return Err("学习页面加载失败，请重新打开"),
                Load::AwaitingStart | Load::Loading(_) => pump(stop, until)?,
            }
        }
    }

    fn load_demo(&self) -> Outcome<()> {
        if self.platform != "demo" || self.navigation.demo_once.replace(true) {
            return Err(ADDRESS);
        }
        self.navigation.load.set(Load::AwaitingStart);
        unsafe { self.view.web.NavigateToString(&HSTRING::from(DEMO)) }.map_err(|_| {
            self.navigation.demo_once.set(false);
            INIT
        })
    }

    fn configure(&self) -> windows::core::Result<()> {
        let web = &self.view.web;
        let platform = self.platform.clone();
        let start = self.navigation.clone();
        let change = self.navigation.clone();
        let end = self.navigation.clone();
        let mut token = 0;
        unsafe {
            // View::new already disables web messages and handles all popups.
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
                    start.changed();
                    let Some(args) = args else {
                        start.demo_once.set(false);
                        start.rejected();
                        return Ok(());
                    };
                    let mut uri = PWSTR::null();
                    let mut id = 0;
                    let uri = args
                        .Uri(&mut uri)
                        .map(|_| take_pwstr(uri))
                        .unwrap_or_default();
                    if start.permits_start(&platform, &uri) && args.NavigationId(&mut id).is_ok() {
                        start.started(id);
                    } else {
                        start.rejected();
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            // Also invalidate on same-document history and fragment changes.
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
                        let mut id = 0;
                        let mut ok = Default::default();
                        args.NavigationId(&mut id)?;
                        args.IsSuccess(&mut ok)?;
                        end.completed(id, ok.as_bool());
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
            SetWindowTextW(self.view.window.0, &HSTRING::from(title(&self.platform)))?;
            self.view.ctrl.0.SetIsVisible(true)
        }
    }

    fn check_open(&self, stop: &AtomicBool) -> Outcome<()> {
        if stop.load(Ordering::Relaxed) || !unsafe { IsWindowVisible(self.view.window.0) }.as_bool()
        {
            return Err(CANCEL);
        }
        Ok(())
    }

    pub(crate) fn step(&self, stop: &AtomicBool) -> Outcome<()> {
        pump(stop, Instant::now() + Duration::from_secs(25))?;
        self.check_open(stop)
    }

    fn visible(&self, stop: &AtomicBool) -> Outcome<()> {
        self.check_open(stop)?;
        unsafe {
            let mut visible = Default::default();
            self.view
                .ctrl
                .0
                .IsVisible(&mut visible)
                .map_err(|_| UNAVAILABLE)?;
            if !visible.as_bool() || IsIconic(self.view.window.0).as_bool() {
                return Err(HIDDEN);
            }
        }
        Ok(())
    }

    fn document(&self, stop: &AtomicBool) -> Outcome<Document> {
        let generation = self.navigation.generation.get();
        let source = unsafe {
            let mut source = PWSTR::null();
            self.view.web.Source(&mut source).map_err(|_| UNAVAILABLE)?;
            take_pwstr(source)
        };
        if !allowed(&self.platform, &source) {
            return Err(ADDRESS);
        }
        self.visible(stop)?;
        if generation != self.navigation.generation.get()
            || self.navigation.load.get() != Load::Ready
        {
            return Err(CHANGED);
        }
        Ok(Document { source, generation })
    }

    pub(crate) fn execute(&self, cmd: &Value, stop: &AtomicBool) -> Outcome<Value> {
        self.check_open(stop)?;
        let op = cmd["op"].as_str().ok_or("缺少学习操作")?;
        if op != "tick" {
            if matches!(op, "play" | "pause") {
                self.media.replace(MediaPage::Idle);
            }
            return self.execute_once(op, cmd, stop);
        }
        poll_tick(
            || {
                self.check_open(stop)?;
                self.media.borrow().check(
                    cmd["suppressAdvance"] == true,
                    self.navigation.generation.get(),
                    self.navigation.load.get(),
                )
            },
            || self.execute_once(op, cmd, stop),
        )
    }

    fn execute_once(&self, op: &str, cmd: &Value, stop: &AtomicBool) -> Outcome<Value> {
        if op == "receipt" {
            self.wait_loaded(stop)?;
        }
        let before = self.document(stop)?;
        if op == "tick"
            && let MediaPage::Playing(bound) = &*self.media.borrow()
            && bound != &before
        {
            return Err(CHANGED);
        }
        self.preview
            .begin(op, cmd["review"].as_bool() == Some(true), &before)?;
        let script = HSTRING::from(crate::study::script(&self.platform, cmd, &before.source));
        let (tx, rx) = mpsc::channel();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
            let _ = tx.send(result.map_err(|_| UNAVAILABLE).and_then(|_| decode(&json)));
            Ok(())
        }));
        self.step(stop)?;
        if self.document(stop)? != before {
            return Err(CHANGED);
        }
        unsafe { self.view.web.ExecuteScript(&script, &handler) }.map_err(|_| UNAVAILABLE)?;
        // A missing tick callback must not hold the command loop for 25 seconds.
        // Each request owns its channel so a late callback cannot answer another tick.
        let result = if op == "tick" {
            receive_until(&rx, stop, Instant::now() + TICK_TIMEOUT)
        } else {
            receive(rx, stop)
        };
        self.check_open(stop)?;
        let reply = result.map_err(|_| UNAVAILABLE)??;
        let status = script_status(&reply)?;
        if matches!(op, "play" | "tick") {
            if status == "next" {
                // A click may already have navigated by the time it is acknowledged.
                if op != "tick" || cmd["next"] != true || cmd["suppressAdvance"] == true {
                    return Err(SCRIPT);
                }
                self.visible(stop)?;
            } else if matches!(status, "playing" | "starting" | "missing" | "ended")
                && self.document(stop)? != before
            {
                return Err(CHANGED);
            }
            self.media.borrow_mut().observe(status, before);
            return Ok(reply);
        }
        self.visible(stop)?;
        self.preview
            .finish(op, status, before, || self.document(stop))?;
        Ok(reply)
    }
}

fn script_status(reply: &Value) -> Outcome<&str> {
    // WebView2 reports some execution failures as JSON null. A page cannot
    // request a retry itself, even if it returns the adapter's reserved status.
    match reply["status"].as_str() {
        None if reply.is_null() => Err(UNAVAILABLE),
        None | Some("unavailable") => Err(SCRIPT),
        Some(status) => Ok(status),
    }
}

fn decode(raw: &str) -> Outcome<Value> {
    if raw.len() > MAX_RESULT {
        return Err("学习页面返回内容超过上限");
    }
    serde_json::from_str(raw).map_err(|_| SCRIPT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_requested_embedded_navigation_can_use_data_once() {
        let nav = Navigation::default();
        let mut uri = String::from("data:text/html;charset=UTF-8;base64,");
        let start = uri.len();
        uri.extend(demo_base64().map(char::from));
        assert!(!allowed("demo", &uri));
        assert!(!nav.permits_start("demo", &uri));
        nav.demo_once.set(true);
        assert!(nav.permits_start("demo", &uri));
        assert!(!nav.permits_start("demo", &uri));
        nav.demo_once.set(true);
        assert!(!nav.permits_start("pta", &uri));
        let mut changed = uri.clone();
        let replacement = if uri.as_bytes()[start] == b'A' {
            "B"
        } else {
            "A"
        };
        changed.replace_range(start..start + 1, replacement);
        for other in [
            changed.as_str(),
            "data:text/html;base64,QQ==",
            "about:blank#x",
        ] {
            nav.demo_once.set(true);
            assert!(!nav.permits_start("demo", other));
            assert!(!nav.permits_start("demo", &uri));
        }
        nav.demo_once.set(true);
        assert!(nav.permits_start("demo", "about:blank"));
        assert!(!nav.permits_start("demo", "about:blank"));
    }

    #[test]
    fn demo_is_local_and_official_navigation_is_platform_scoped() {
        assert_eq!(title("demo"), "学习助手 · 离线示例");
        assert_eq!(title("mooc"), "学习助手 · 中国大学 MOOC · 需要本人登录");
        let official = "https://test.pintia.cn/demo";
        assert!(allowed("pta", official));
        assert!(!allowed("mooc", official));
        assert!(!allowed("demo", official));
        assert!(allowed("demo", "about:blank"));
        assert!(!allowed("pta", "about:blank"));
        for other in [
            "about:blank#x",
            "https://pintia.cn.invalid/",
            "file:///demo",
        ] {
            assert!(!allowed("demo", other));
            assert!(!allowed("pta", other));
        }
        // Even an accidental acceptance must never start a browser in this test.
        let stop = AtomicBool::new(true);
        for (platform, target) in [
            ("demo", Some("about:blank")),
            ("pta", None),
            ("mooc", Some(official)),
            ("unknown", Some(official)),
        ] {
            assert_eq!(
                Page::open(Path::new("."), platform, target, &stop).err(),
                Some(ADDRESS)
            );
        }
    }

    fn doc(source: &str, generation: u64) -> Document {
        Document {
            source: source.to_owned(),
            generation,
        }
    }

    #[test]
    fn only_transient_tick_errors_on_the_same_open_page_are_retryable() {
        let wait = json!({"status":"unavailable"});
        for error in [UNAVAILABLE, HIDDEN] {
            assert_eq!(poll_tick(|| Ok(()), || Err(error)), Ok(wait.clone()));
            for terminal in [CANCEL, CHANGED] {
                let open = Cell::new(Ok(()));
                let result = poll_tick(
                    || open.get(),
                    || {
                        open.set(Err(terminal));
                        Err(error)
                    },
                );
                assert_eq!(result, Err(terminal));
            }
        }
        for error in [CANCEL, ADDRESS, CHANGED, SCRIPT] {
            assert_eq!(poll_tick(|| Ok(()), || Err(error)), Err(error));
        }
        assert_eq!(script_status(&Value::Null), Err(UNAVAILABLE));
        assert_eq!(script_status(&wait), Err(SCRIPT));
        assert_eq!(script_status(&json!({})), Err(SCRIPT));
        for status in ["blocked", "changed", "paused"] {
            let reply = json!({"status":status});
            assert_eq!(script_status(&reply), Ok(status));
            assert_eq!(poll_tick(|| Ok(()), || Ok(reply.clone())), Ok(reply));
        }
    }

    #[test]
    fn only_a_confirmed_chapter_change_can_poll_a_new_document() {
        let mut media = MediaPage::Idle;
        assert_eq!(media.check(false, 1, Load::Ready), Err(CHANGED));
        media.observe("playing", doc("a", 1));
        assert_eq!(media.check(false, 1, Load::Ready), Ok(()));
        assert_eq!(media.check(true, 1, Load::Ready), Err(CHANGED));
        assert_eq!(media.check(false, 2, Load::Ready), Err(CHANGED));
        assert_eq!(media.check(false, 2, Load::Loading(2)), Err(CHANGED));
        media.observe("next", doc("a", 1));
        let waiting = poll_tick(
            || media.check(true, 2, Load::Loading(2)),
            || panic!("navigation must not run script"),
        );
        assert_eq!(waiting, Ok(json!({"status":"unavailable"})));
        let load = Cell::new(Load::Ready);
        let in_flight = poll_tick(
            || media.check(true, 2, load.get()),
            || {
                load.set(Load::Loading(2));
                Err(CHANGED)
            },
        );
        assert_eq!(in_flight, waiting);
        assert_eq!(media.check(true, 2, Load::Failed), Err(CHANGED));
        media.observe("ended", doc("a", 1));
        assert_eq!(media.check(true, 2, Load::Ready), Ok(()));
        media.observe("playing", doc("b", 2));
        assert_eq!(media.check(false, 2, Load::Ready), Ok(()));
        assert_eq!(media.check(false, 3, Load::Ready), Err(CHANGED));
        media.observe("blocked", doc("b", 2));
        assert_eq!(media.check(false, 2, Load::Ready), Err(CHANGED));
    }

    fn scanned() -> Preview {
        let preview = Preview::default();
        preview.begin("scan", false, &doc("a", 1)).unwrap();
        preview
            .finish("scan", "scanned", doc("a", 1), || Ok(doc("a", 1)))
            .unwrap();
        preview
    }

    #[test]
    fn automatic_rescan_cannot_replace_a_preview_after_navigation() {
        for op in ["scan", "fill", "submit"] {
            for changed in [doc("b", 1), doc("a", 2)] {
                let preview = scanned();
                assert_eq!(preview.begin(op, false, &changed), Err(CHANGED));
                assert_eq!(preview.begin("submit", false, &changed), Err(CHANGED));
            }
        }
        assert_eq!(
            Preview::default().begin("scan", true, &doc("a", 1)),
            Err(CHANGED)
        );
        for op in ["scan", "fill", "submit"] {
            let p = scanned();
            p.begin(op, true, &doc("a", 1)).unwrap();
            assert_eq!(
                p.finish(op, "blocked", doc("a", 1), || Ok(doc("a", 2))),
                Err(CHANGED)
            );
            assert_eq!(p.begin("submit", false, &doc("a", 1)), Err(CHANGED));
        }
    }

    #[test]
    fn submit_consumes_a_stable_preview_even_when_the_click_navigates() {
        let p = scanned();
        for op in ["play", "pause", "tick", "receipt"] {
            p.begin(op, false, &doc("b", 2)).unwrap();
        }
        for (op, status) in [("scan", "scanned"), ("fill", "filled")] {
            p.begin(op, true, &doc("a", 1)).unwrap();
            p.finish(op, status, doc("a", 1), || Ok(doc("a", 1)))
                .unwrap();
        }
        p.begin("submit", false, &doc("a", 1)).unwrap();
        p.finish("submit", "sent", doc("a", 1), || Ok(doc("b", 2)))
            .unwrap();
        assert_eq!(p.begin("submit", false, &doc("a", 1)), Err(CHANGED));
        p.begin("receipt", false, &doc("b", 2)).unwrap();
    }

    #[test]
    fn stale_completions_cannot_unlock_a_loading_or_failed_document() {
        let nav = Navigation::default();
        assert_eq!(nav.load.get(), Load::AwaitingStart);
        nav.completed(0, true);
        assert_eq!(nav.load.get(), Load::AwaitingStart);
        nav.rejected();
        assert_eq!(nav.load.get(), Load::Failed);
        nav.started(1);
        nav.started(2);
        nav.completed(1, true);
        assert_eq!(nav.load.get(), Load::Loading(2));
        nav.completed(2, false);
        assert_eq!(nav.load.get(), Load::Failed);
        nav.started(3);
        nav.completed(3, true);
        assert_eq!(nav.load.get(), Load::Ready);
    }

    #[test]
    fn result_limit_is_in_bytes_and_parse_errors_are_redacted() {
        let mut raw = r#"{"status":"合成"}"#.to_owned();
        raw.push_str(&" ".repeat(MAX_RESULT - raw.len()));
        assert!(decode(&raw).is_ok());
        raw.push(' ');
        assert_eq!(decode(&raw).err(), Some("学习页面返回内容超过上限"));
        assert_eq!(decode("invalid").err(), Some(SCRIPT));
    }

    #[test]
    fn demo_tick_waits_for_visibility_but_stops_on_reload_or_close() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let page = Page::open(dir.path(), "demo", None, &stop).unwrap();
        let mut cmd = json!({"op":"play", "rate":1.0, "next":false, "suppressAdvance":false});
        let started = page.execute(&cmd, &stop).unwrap();
        assert!(matches!(
            started["status"].as_str(),
            Some("playing" | "starting")
        ));

        // Simulate a lost observation deterministically, without sleeping or
        // relying on another foreground window to occlude this one.
        unsafe { page.view.ctrl.0.SetIsVisible(false).unwrap() };
        cmd["op"] = json!("tick");
        assert_eq!(
            page.execute(&cmd, &stop),
            Ok(json!({"status":"unavailable"}))
        );
        assert_eq!(page.execute(&json!({"op":"scan"}), &stop), Err(HIDDEN));
        unsafe { page.view.ctrl.0.SetIsVisible(true).unwrap() };
        cmd["recover"] = json!(true);
        let resumed = page.execute(&cmd, &stop).unwrap();
        assert!(matches!(
            resumed["status"].as_str(),
            Some("playing" | "starting")
        ));

        page.load_demo().unwrap();
        page.wait_loaded(&stop).unwrap();
        assert_eq!(page.execute(&cmd, &stop), Err(CHANGED));
        unsafe {
            let _ = ShowWindow(page.view.window.0, SW_HIDE);
        }
        assert_eq!(page.execute(&cmd, &stop), Err(CANCEL));
    }

    #[test]
    fn isolated_demo_rejects_identical_reload_and_window_close() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let page = Page::open(dir.path(), "demo", None, &stop).unwrap();
        // The worker advertises readiness as soon as open returns. A user can
        // request the very first scan without an extra pump or a retry.
        assert_eq!(page.navigation.load.get(), Load::Ready);
        assert!(page.document(&stop).unwrap().source == "about:blank");
        let scan = json!({"op":"scan"});
        assert!(page.execute(&scan, &stop).unwrap()["status"] == "scanned");
        let generation = page.navigation.generation.get();
        page.load_demo().unwrap();
        page.wait_loaded(&stop).unwrap();
        assert_ne!(generation, page.navigation.generation.get());
        assert_eq!(page.execute(&scan, &stop).err(), Some(CHANGED));
        assert_eq!(
            page.execute(&json!({"op":"submit"}), &stop).err(),
            Some(CHANGED)
        );
        stop.store(true, Ordering::Relaxed);
        assert_eq!(page.wait_loaded(&stop), Err(CANCEL));
        assert_eq!(page.execute(&scan, &stop).err(), Some(CANCEL));
        stop.store(false, Ordering::Relaxed);
        unsafe {
            let _ = ShowWindow(page.view.window.0, SW_HIDE);
        }
        assert_eq!(page.step(&stop), Err(CANCEL));
        assert_eq!(page.wait_loaded(&stop), Err(CANCEL));
    }
}
