//! A dedicated STA owns the preview WebView2 profile. No cookies are exported.
use super::system::Local;
use serde_json::Value;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use study_task_app::pta::{self, CANCEL, DENIED, LIMIT, LOGIN, NETWORK};
use study_task_store::{RetryPlan, Selection};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR, w},
};
const INIT: &str = "无法启动独立 WebView2 窗口";
const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
type Outcome<T> = std::result::Result<T, &'static str>;
#[derive(Clone, Copy, PartialEq)]
pub enum Job {
    Login,
    Catalog,
    Sync,
    Clear,
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
struct Controller(ICoreWebView2Controller);
impl Drop for Controller {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Close();
        }
    }
}
unsafe extern "system" fn window_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_CLOSE {
            let _ = ShowWindow(h, SW_HIDE);
            return LRESULT(0);
        }
        DefWindowProcW(h, m, w, l)
    }
}
fn pump(stop: &AtomicBool, until: Instant) -> Outcome<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(CANCEL);
    }
    if Instant::now() > until {
        return Err(NETWORK);
    }
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    std::thread::sleep(Duration::from_millis(8));
    Ok(())
}
fn receive<T>(rx: mpsc::Receiver<T>, stop: &AtomicBool) -> Outcome<T> {
    receive_until(&rx, stop, Instant::now() + Duration::from_secs(25))
}
fn receive_until<T>(rx: &mpsc::Receiver<T>, stop: &AtomicBool, until: Instant) -> Outcome<T> {
    loop {
        match rx.try_recv() {
            Ok(v) => return Ok(v),
            Err(mpsc::TryRecvError::Disconnected) => return Err(INIT),
            _ => pump(stop, until)?,
        }
    }
}
struct View {
    web: ICoreWebView2_2,
    ctrl: Controller,
    env: ICoreWebView2Environment2,
    window: Window,
    _apt: Apartment,
}
impl View {
    fn new(path: &Path, stop: &AtomicBool) -> Outcome<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|_| INIT)?;
            let apt = Apartment;
            if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() || path.is_symlink() {
                return Err("请使用独立登录目录");
            }
            std::fs::create_dir_all(path).map_err(|_| INIT)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: HINSTANCE(GetModuleHandleW(None).map_err(|_| INIT)?.0),
                lpszClassName: w!("StudyTaskPreviewPTA"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let window = Window(
                CreateWindowExW(
                    Default::default(),
                    class.lpszClassName,
                    w!("PTA 官方登录  ·  登录后关闭窗口以读取课程"),
                    WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    950,
                    690,
                    None,
                    None,
                    Some(class.hInstance),
                    None,
                )
                .map_err(|_| INIT)?,
            );
            let (tx, rx) = mpsc::channel();
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(path),
                None,
                &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                    move |result, env| {
                        let _ = tx.send(result.ok().and(env));
                        Ok(())
                    },
                )),
            )
            .map_err(|_| INIT)?;
            let env = receive(rx, stop)?
                .ok_or(INIT)?
                .cast::<ICoreWebView2Environment2>()
                .map_err(|_| INIT)?;
            let (tx, rx) = mpsc::channel();
            // OS overrides must never redirect login or profile clearing to another app.
            let mut folder = PWSTR::null();
            env.cast::<ICoreWebView2Environment7>()
                .and_then(|v| v.UserDataFolder(&mut folder))
                .map_err(|_| INIT)?;
            let actual = take_pwstr(folder);
            if std::fs::canonicalize(actual).map_err(|_| INIT)?
                != path.canonicalize().map_err(|_| INIT)?
            {
                return Err("登录目录不匹配，已停止操作");
            }
            env.CreateCoreWebView2Controller(
                window.0,
                &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |result, c| {
                        let _ = tx.send(result.ok().and(c));
                        Ok(())
                    },
                )),
            )
            .map_err(|_| INIT)?;
            let ctrl = Controller(receive(rx, stop)?.ok_or(INIT)?);
            let mut rect = RECT::default();
            GetClientRect(window.0, &mut rect).map_err(|_| INIT)?;
            ctrl.0.SetBounds(rect).map_err(|_| INIT)?;
            let web = ctrl
                .0
                .CoreWebView2()
                .and_then(|w| w.cast::<ICoreWebView2_2>())
                .map_err(|_| INIT)?;
            let settings = web.Settings().map_err(|_| INIT)?;
            settings.SetAreDevToolsEnabled(false).map_err(|_| INIT)?;
            settings.SetIsWebMessageEnabled(false).map_err(|_| INIT)?;
            settings.SetIsScriptEnabled(false).map_err(|_| INIT)?;
            let mut token = 0;
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|_, a| {
                    if let Some(a) = a {
                        a.SetHandled(true)?
                    }
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|_| INIT)?;
            Ok(Self {
                web,
                ctrl,
                env,
                window,
                _apt: apt,
            })
        }
    }
    fn login(&self, stop: &AtomicBool) -> Outcome<()> {
        unsafe {
            let mut token = 0;
            self.web
                .add_NavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(|_, a| {
                        if let Some(a) = a {
                            let mut p = PWSTR::null();
                            a.Uri(&mut p)?;
                            let uri = take_pwstr(p);
                            if !uri.starts_with("https://pintia.cn/")
                                && !uri.starts_with("https://passport.pintia.cn/")
                            {
                                a.SetCancel(true)?
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| INIT)?;
            self.web
                .Settings()
                .and_then(|s| s.SetIsScriptEnabled(true))
                .map_err(|_| INIT)?;
            self.ctrl.0.SetIsVisible(true).map_err(|_| INIT)?;
            let _ = ShowWindow(self.window.0, SW_SHOW);
            self.web
                .Navigate(w!(
                    "https://pintia.cn/auth/login?redirect=https%3A%2F%2Fpintia.cn%2Fcourse-class"
                ))
                .map_err(|_| INIT)?;
            let until = Instant::now() + Duration::from_secs(900);
            while IsWindowVisible(self.window.0).as_bool() {
                pump(stop, until)?
            }
            Ok(())
        }
    }
    fn clear(&self, stop: &AtomicBool) -> Outcome<()> {
        unsafe {
            let profile = self
                .web
                .cast::<ICoreWebView2_13>()
                .and_then(|w| w.Profile())
                .and_then(|p| p.cast::<ICoreWebView2Profile2>())
                .map_err(|_| INIT)?;
            let (tx, rx) = mpsc::channel();
            profile
                .ClearBrowsingDataAll(&ClearBrowsingDataCompletedHandler::create(Box::new(
                    move |r| {
                        let _ = tx.send(r.is_ok());
                        Ok(())
                    },
                )))
                .map_err(|_| INIT)?;
            receive(rx, stop)?.then_some(()).ok_or("未能清除登录")
        }
    }
    fn get(&self, url: &str, stop: &AtomicBool) -> Outcome<Value> {
        use std::{cell::Cell, rc::Rc};
        if stop.load(Ordering::Relaxed) {
            return Err(CANCEL);
        }
        let (tx, rx) = mpsc::channel();
        let redirect = tx.clone();
        let (content, body) = mpsc::channel();
        let active = Rc::new(Cell::new(None));
        let started = active.clone();
        let target = url.to_owned();
        let mut nav = 0;
        let mut token = 0;
        let mut done = 0;
        unsafe {
            self.web
                .add_NavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(move |_, a| {
                        if let Some(a) = a {
                            let mut p = PWSTR::null();
                            let mut id = 0;
                            a.Uri(&mut p)?;
                            if take_pwstr(p) != target || a.NavigationId(&mut id).is_err() {
                                a.SetCancel(true)?;
                                let _ = redirect.send(Err(LOGIN));
                            } else {
                                started.set(Some(id));
                            }
                        }
                        Ok(())
                    })),
                    &mut nav,
                )
                .map_err(|_| NETWORK)?;
            let target = url.to_owned();
            let value = (|| {
                self.web
                    .add_NavigationCompleted(
                        &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                            let Some(args) = args else { return Ok(()) };
                            let mut id = 0;
                            args.NavigationId(&mut id)?;
                            if active.get() == Some(id) {
                                let mut success = Default::default();
                                let mut status = 0;
                                let ok = args.IsSuccess(&mut success).is_ok() && success.as_bool();
                                let _ = args
                                    .cast::<ICoreWebView2NavigationCompletedEventArgs2>()
                                    .and_then(|a| a.HttpStatusCode(&mut status));
                                let _ = tx.send(match status {
                                    200 if ok => Ok(()),
                                    301..=303 | 307 | 308 | 401 => Err(LOGIN),
                                    403 => Err(DENIED),
                                    429 => Err(LIMIT),
                                    _ => Err(NETWORK),
                                });
                            }
                            Ok(())
                        })),
                        &mut done,
                    )
                    .map_err(|_| NETWORK)?;
                self.web
                    .add_WebResourceResponseReceived(
                        &WebResourceResponseReceivedEventHandler::create(Box::new(
                            move |_, args| {
                                let Some(a) = args else { return Ok(()) };
                                let mut p = PWSTR::null();
                                a.Request()?.Uri(&mut p)?;
                                if take_pwstr(p) != target {
                                    return Ok(());
                                }
                                let response = a.Response()?;
                                let mut status = 0;
                                response.StatusCode(&mut status)?;
                                if status == 200 {
                                    let sender = content.clone();
                                    response.GetContent(
                                        &WebResourceResponseViewGetContentCompletedHandler::create(
                                            Box::new(move |r, stream| {
                                                let _ = sender.send(
                                                    r.ok()
                                                        .and(stream)
                                                        .ok_or(NETWORK)
                                                        .and_then(read_json),
                                                );
                                                Ok(())
                                            }),
                                        ),
                                    )?;
                                }
                                Ok(())
                            },
                        )),
                        &mut token,
                    )
                    .map_err(|_| NETWORK)?;
                self.env
                    .CreateWebResourceRequest(
                        &HSTRING::from(url),
                        w!("GET"),
                        None,
                        w!("Accept: application/json\r\nCache-Control: no-cache\r\n"),
                    )
                    .and_then(|req| self.web.NavigateWithWebResourceRequest(&req))
                    .map_err(|_| NETWORK)?;
                let until = Instant::now() + Duration::from_secs(25);
                receive_until(&rx, stop, until)??;
                self.read_body(url, &body, stop, until)
            })();
            let _ = self.web.remove_WebResourceResponseReceived(token);
            let _ = self.web.remove_NavigationCompleted(done);
            let _ = self.web.remove_NavigationStarting(nav);
            if value.is_err() {
                let _ = self.web.Stop();
            }
            value
        }
    }

    fn read_body(
        &self,
        url: &str,
        body: &mpsc::Receiver<Outcome<Value>>,
        stop: &AtomicBool,
        until: Instant,
    ) -> Outcome<Value> {
        // A successful JSON navigation can finish without a GetContent callback.
        // Only read that exact, already-loaded JSON document. Never repeat the GET
        // or enable page scripts, and never substitute for invalid or oversized data.
        let grace = Instant::now() + Duration::from_millis(350);
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(CANCEL);
            }
            match body.try_recv() {
                Ok(reply) => return reply,
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if Instant::now() >= grace {
                break;
            }
            pump(stop, until)?;
        }
        if Instant::now() >= until {
            return Err(NETWORK);
        }
        let source = serde_json::Value::String(url.to_owned());
        let script = format!(
            r#"(() => {{
            if (location.href !== {source} || document.contentType !== 'application/json' || document.readyState !== 'complete') return null;
            const pre = document.querySelector('body > pre:only-of-type');
            if (!pre || pre.childElementCount || pre.textContent.length > {MAX_JSON_BYTES}) return null;
            return pre.textContent;
        }})()"#
        );
        let (tx, rx) = mpsc::channel();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |r, raw| {
            let _ = tx.send(
                r.ok()
                    .and_then(|_| serde_json::from_str::<String>(&raw).ok()),
            );
            Ok(())
        }));
        unsafe { self.web.ExecuteScript(&HSTRING::from(script), &handler) }.map_err(|_| NETWORK)?;
        let text = receive_until(&rx, stop, until)?;
        if stop.load(Ordering::Relaxed) {
            return Err(CANCEL);
        }
        // Prefer a stream that arrived while the document was being read,
        // including a size or parsing failure from the original response.
        if let Ok(reply) = body.try_recv() {
            return reply;
        }
        let text = text.ok_or(NETWORK)?;
        if text.len() > MAX_JSON_BYTES {
            return Err("响应超过上限");
        }
        serde_json::from_str(&text).map_err(|_| "未识别的数据结构")
    }
}
fn read_json(stream: IStream) -> Outcome<Value> {
    let mut bytes = vec![];
    let mut chunk = [0u8; 16384];
    loop {
        let mut n = 0;
        unsafe {
            stream
                .Read(chunk.as_mut_ptr().cast(), chunk.len() as _, Some(&mut n))
                .ok()
                .map_err(|_| NETWORK)?;
        }
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n as usize]);
        if bytes.len() > MAX_JSON_BYTES {
            return Err("响应超过上限");
        }
    }
    serde_json::from_slice(&bytes).map_err(|_| "未识别的数据结构")
}
pub fn run(
    path: &Path,
    job: Job,
    selection: &Selection,
    retry: Option<&RetryPlan>,
    stop: &AtomicBool,
) -> Outcome<pta::Report> {
    let view = View::new(path, stop)?;
    if job == Job::Clear {
        view.clear(stop)?;
        return Ok(pta::Report::default());
    }
    let reader = if job == Job::Login {
        view.login(stop)?;
        unsafe {
            view.ctrl.0.Close().map_err(|_| INIT)?;
        }
        View::new(path, stop)?
    } else {
        view
    };
    Ok(pta::run_scoped(
        |url| reader.get(url, stop),
        (job == Job::Sync).then_some(selection),
        retry,
        &Local,
    ))
}
pub(crate) mod classroom;
pub(crate) mod portal;
#[cfg(test)]
mod tests;
