//! A separate test executable keeps the loopback navigation policy out of the
//! shipping helper. Each child runs the same pipe server on its GTK main thread.
#[allow(unused_imports)]
#[path = "../src/main.rs"]
mod helper;

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use study_webview_linux::{Document, Fault, Purpose, Reply, Request, read_frame, write_frame};

struct Pipe(Child);
impl Pipe {
    fn new(path: &Path, purpose: Purpose) -> Self {
        let mut pipe = Self(
            Command::new(std::env::current_exe().unwrap())
                .arg("--serve")
                .env_remove("HTTP_PROXY")
                .env_remove("HTTPS_PROXY")
                .env_remove("ALL_PROXY")
                .env_remove("http_proxy")
                .env_remove("https_proxy")
                .env_remove("all_proxy")
                .env("NO_PROXY", "127.0.0.1")
                .env("no_proxy", "127.0.0.1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        pipe.call(Request::Begin {
            profile: path.into(),
            platform: "loopback".into(),
            purpose,
        })
        .unwrap();
        pipe
    }

    fn call(&mut self, q: Request) -> Reply {
        write_frame(self.0.stdin.as_mut().unwrap(), &q).unwrap();
        read_frame(self.0.stdout.as_mut().unwrap()).unwrap()
    }

    fn snapshot(&mut self) -> Document {
        serde_json::from_value(self.call(Request::Snapshot).unwrap()).unwrap()
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.0.stdin.take();
        for _ in 0..100 {
            if self.0.try_wait().unwrap().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn http() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut reader = BufReader::new(&stream);
            let mut first = String::new();
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            let route = first.split_whitespace().nth(1).unwrap_or_default();
            let mut marker = false;
            let mut accepts_json = false;
            for line in reader.lines().map_while(Result::ok).take(64) {
                if line.is_empty() {
                    break;
                }
                if line.to_lowercase().starts_with("cookie:") && line.contains("fixture=yes") {
                    marker = true;
                }
                if line.to_lowercase().starts_with("accept:")
                    && (line.contains("application/json") || line.contains("*/*"))
                {
                    accepts_json = true;
                }
            }
            let mut status = "200 OK";
            let mut extra = "";
            let text = match route {
                "/remember" => {
                    extra = "Set-Cookie: fixture=yes; Max-Age=3600; Path=/; HttpOnly\r\n";
                    "{}"
                }
                "/check" if !first.starts_with("GET ") || !accepts_json => {
                    status = "400 Bad Request";
                    "{}"
                }
                "/check" if marker => r#"{"present":true}"#,
                "/check" => r#"{"present":false}"#,
                "/login" => {
                    status = "401 Unauthorized";
                    "{}"
                }
                "/denied" => {
                    status = "403 Forbidden";
                    "{}"
                }
                "/limit" => {
                    status = "429 Too Many Requests";
                    "{}"
                }
                "/redirect" => {
                    status = "302 Found";
                    extra = "Location: /check\r\n";
                    "{}"
                }
                "/invalid" => "{",
                "/page" => "<html><body>Fixture</body></html>",
                "/courses" => {
                    "<main class='course-list'><div class='course'><a class='course-name' href='https://i.chaoxing.com/course/42'>Fixture</a></div></main>"
                }
                "/unknown" => "<main>Fixture</main>",
                "/signed-out" => "<form id='loginForm'><input type='password'></form>",
                "/challenge" => "<main><p>请完成验证</p></main>",
                _ => {
                    status = "404 Not Found";
                    "{}"
                }
            };
            let mime = if text.starts_with('<') {
                "text/html; charset=utf-8"
            } else {
                "application/json"
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\n{extra}Content-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
        }
    });
    url
}

fn main() {
    if std::env::args().any(|s| s == "--serve") {
        helper::main();
        return;
    }
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        eprintln!("loopback skipped: run with xvfb-run -a");
        return;
    }
    gtk::init().unwrap();
    let url = http();
    check_windows(&url);
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let get = |s: &str| Request::Get(format!("{url}/{s}"));
    let list = |s: &str| Request::List {
        url: format!("{url}/{s}"),
        mode: "courses".into(),
    };
    {
        let mut pipe = Pipe::new(first.path(), Purpose::Metadata);
        assert!(pipe.call(get("check")).unwrap()["present"] == false);
        pipe.call(get("remember")).unwrap();
        assert!(pipe.call(get("check")).unwrap()["present"] == true);
        for (route, fault) in [
            ("invalid", Fault::Invalid),
            ("login", Fault::Login),
            ("denied", Fault::Denied),
            ("limit", Fault::Rate),
            ("redirect", Fault::Login),
            ("page", Fault::Invalid),
        ] {
            assert_eq!(
                pipe.call(get(route)).err(),
                Some(fault),
                "wrong HTTP outcome for {route}"
            );
        }
        assert!(matches!(pipe.call(list("signed-out")), Err(Fault::Login)));
        assert!(matches!(pipe.call(list("challenge")), Err(Fault::Blocked)));
        let courses = pipe.call(list("courses")).unwrap();
        assert!(
            courses["status"] == "ok" && courses["rows"].as_array().is_some_and(|a| a.len() == 1)
        );
        assert!(pipe.call(list("unknown")).unwrap()["status"] == "unknown");
    }
    {
        let mut a = Pipe::new(first.path(), Purpose::Metadata);
        let mut b = Pipe::new(second.path(), Purpose::Metadata);
        assert!(a.call(get("check")).unwrap()["present"] == true);
        assert!(b.call(get("check")).unwrap()["present"] == false);
        a.call(Request::Clear).unwrap();
        assert!(a.call(get("check")).unwrap()["present"] == false);
    }
    let mut pipe = Pipe::new(first.path(), Purpose::Classroom);
    pipe.call(Request::Open(Some(format!("{url}/page"))))
        .unwrap();
    let original = pipe.snapshot();
    let execute = |doc: &Document, script: &str| Request::Execute {
        document: doc.clone(),
        op: "scan".into(),
        script: script.into(),
    };
    pipe.call(execute(&original, "(() => {setTimeout(()=>history.pushState(null,'','/other'),60);return {status:'scanned'}})()")).unwrap();
    thread::sleep(Duration::from_millis(250));
    let other = pipe.snapshot();
    assert!(other.source != original.source && other.generation != original.generation);
    assert!(matches!(
        pipe.call(execute(&original, "({status:'scanned'})")),
        Err(Fault::Changed)
    ));
    pipe.call(execute(
        &other,
        "(() => {setTimeout(()=>history.back(),60);return {status:'scanned'}})()",
    ))
    .unwrap();
    thread::sleep(Duration::from_millis(250));
    let back = pipe.snapshot();
    assert!(back.source == original.source && back.generation != original.generation);
    assert!(matches!(
        pipe.call(execute(&original, "({status:'scanned'})")),
        Err(Fault::Changed)
    ));
    println!(
        "loopback: GET/status/redirect, metadata guards, isolated persistent profiles, clear, history change and return passed"
    );
}

// Exercise actual mapping, hiding and GTK delete events without a window manager.
fn check_windows(base: &str) {
    use gtk::prelude::*;
    use helper::{
        navigation::Mode,
        view::{View, wait},
    };
    use webkit2gtk::WebsiteDataManagerExt;
    let manager = webkit2gtk::WebsiteDataManager::new_ephemeral();
    manager.set_network_proxy_settings(webkit2gtk::NetworkProxyMode::NoProxy, None);
    let context = webkit2gtk::WebContext::with_website_data_manager(&manager);
    for mode in [Mode::Login, Mode::Study] {
        let until = std::time::Instant::now() + Duration::from_secs(12);
        let view = View::new(&context, "loopback", mode, &format!("{base}/page")).unwrap();
        view.start().unwrap();
        let doc = view.ready(until).unwrap();
        let window = gtk::Window::list_toplevels()
            .into_iter()
            .find(|w| w.is_mapped())
            .unwrap()
            .downcast::<gtk::Window>()
            .unwrap();
        if mode == Mode::Study {
            window.hide();
            assert_eq!(
                view.execute(&doc, "scan", "({status:'scanned'})", until)
                    .err(),
                Some(Fault::Hidden)
            );
            window.show_all();
        }
        window.close();
        if mode == Mode::Login {
            view.login(until).unwrap();
        }
        wait(until, || Ok(view.closed().then_some(()))).unwrap();
        assert_eq!(
            view.execute(&doc, "scan", "({status:'scanned'})", until)
                .err(),
            Some(Fault::Cancel)
        );
    }
}
