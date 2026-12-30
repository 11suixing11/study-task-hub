use super::*;
use crate::study::{Action, Assistant, Command, EXAMPLE, Event, Session};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::Path,
    thread,
    time::{Duration, Instant},
};

const KEY: &str = "placeholder-only";

#[test]
fn connection_test_uses_only_a_fixed_question_without_granting_permission() {
    let (mut repo, mut a) = fixture();
    let (base, worker) = server(200, chat(r#"{"answers":[{"id":1,"values":["9"]}]}"#));
    a.controls.model = config(Protocol::Chat, &base);
    a.controls.bank = "local-only => private-draft".into();
    a.controls.gaps.push(gap(1, "local-only"));
    a.action(&mut repo, Action::TestModel).unwrap();
    wait(&mut a, &mut repo);
    let body = worker.join().unwrap().body.to_string();
    assert!(
        body.contains("哪个数字最大")
            && !body.contains("local-only")
            && !body.contains("private-draft")
    );
    assert!(a.status.contains("样题已通过") && !a.controls.ai_enabled && a.model_answers.is_none());
    assert!(a.session.is_none() && repo.study_model().unwrap().is_none());
}

#[test]
fn cancellation_page_switch_and_close_discard_late_model_replies() {
    for case in 0..3 {
        let (mut repo, mut a) = fixture();
        let (events, rx) = mpsc::channel();
        let (tx, commands) = mpsc::channel();
        a.session = Some(Session {
            tx,
            rx,
            demo: false,
            stop: Arc::default(),
        });
        a.controls.ai_enabled = true;
        a.controls.gaps.push(gap(1, "new"));
        let stop = Arc::new(AtomicBool::new(false));
        let (pending, result) = mpsc::channel();
        a.model_job = Some(Job {
            stop: stop.clone(),
            result,
            count: 1,
            testing: false,
        });
        a.busy = true;
        events.send(Event::Ready).unwrap();
        a.receive(&mut repo);
        assert!(a.busy && a.action(&mut repo, Action::Submit).is_err());
        match case {
            0 => a.action(&mut repo, Action::CancelModel).unwrap(),
            1 => events
                .send(Event::Media {
                    status: "next",
                    position: 0,
                    duration: 0,
                    advanced: true,
                })
                .unwrap(),
            _ => a.action(&mut repo, Action::Close).unwrap(),
        }
        a.receive(&mut repo);
        assert!(stop.load(Ordering::Acquire) && pending.send(Answers::default()).is_err());
        assert!(commands.try_recv().is_err() && !a.can_submit && !a.busy);
        assert_eq!(a.controls.gaps.len(), usize::from(case == 0));
    }
}

#[test]
fn partial_ai_then_manual_refill_keeps_draft_free_of_model_answers() {
    let (mut repo, mut a) = fixture();
    let (events, rx) = mpsc::channel();
    let (tx, commands) = mpsc::channel();
    a.session = Some(Session {
        tx,
        rx,
        demo: false,
        stop: Arc::default(),
    });
    a.controls.ai_enabled = true;
    let (base, worker) = server(
        200,
        chat(r#"{"answers":[{"id":1,"values":["generated"]}]}"#),
    );
    a.controls.model = config(Protocol::Chat, &base);
    let preview = |filled| Event::Quiz {
        status: "preview",
        review: vec!["1. first".into(), "2. second".into()],
        gaps: vec![gap(1, "first"), gap(2, "second")][filled..].to_vec(),
        total: 2,
        filled: filled as u32,
        complete: true,
        can_submit: filled == 2,
        sent: false,
        confirmed: false,
    };
    a.action(&mut repo, Action::Fill).unwrap();
    assert!(matches!(commands.try_recv(), Ok(Command::Quiz("fill", _))));
    events.send(preview(0)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        a.receive(&mut repo);
        if let Ok(Command::Quiz("refill", text)) = commands.try_recv() {
            assert!(text == "first => generated");
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    worker.join().unwrap();
    events.send(preview(1)).unwrap();
    a.receive(&mut repo);
    assert!(a.controls.bank.is_empty() && !a.can_submit && !a.busy && a.model_job.is_none());
    a.controls.typed[0] = "manual".into();
    a.action(&mut repo, Action::Supplement).unwrap();
    assert!(
        matches!(commands.try_recv(),Ok(Command::Quiz("refill",s)) if s.contains("generated") && s.contains("manual"))
    );
    events.send(preview(2)).unwrap();
    a.receive(&mut repo);
    assert!(a.controls.bank == "second => manual" && a.can_submit && !a.submitted);
    a.action(&mut repo, Action::Save).unwrap();
    a.close(&mut repo);
    let task = repo.list().unwrap().remove(0);
    a.select(&mut repo, &task);
    assert!(a.controls.bank == "second => manual");
}

fn gap(number: usize, stem: &str) -> Gap {
    Gap {
        number,
        question: json!({"kind":"text","stem":stem,"options":[],"extra":"omit-field"}),
    }
}

#[test]
fn a_conflict_or_computed_match_never_leaves_the_bank() {
    let missing = [
        gap(1, "known"),
        gap(2, "conflict"),
        gap(3, "4+4"),
        gap(4, "new"),
    ];
    let bank = "known => private\nconflict => red\nconflict => blue";
    let config_only = config(Protocol::Chat, "http://127.0.0.1");
    assert!(Job::start(&config_only, bank, &missing[..3]).is_err());
    let (base, worker) = server(200, chat(r#"{"answers":[{"id":4,"values":["value"]}]}"#));
    let job = Job::start(&config(Protocol::Chat, &base), bank, &missing).unwrap();
    assert_eq!(job.count, 1);
    let answers = job.result.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(answers.len(), 1);
    let req = worker.join().unwrap();
    let prompt = req.body["messages"][0]["content"].as_str().unwrap();
    assert!(prompt.contains("new"));
    for hidden in ["known", "private", "conflict", "4+4", "omit-field"] {
        assert!(!prompt.contains(hidden));
    }
}

#[test]
fn strict_ids_and_exact_choices_keep_only_individually_valid_answers() {
    let gaps = [
        gap(1, "text"),
        Gap {
            number: 2,
            question: json!({"kind":"single","stem":"pick","options":["alpha","beta"]}),
        },
        Gap {
            number: 3,
            question: json!({"kind":"multi","stem":"multi","options":["red","blue","green"]}),
        },
        Gap {
            number: 4,
            question: json!({"kind":"blanks","stem":"pair","options":[],"slots":["第1空","第2空"]}),
        },
    ];
    for malformed in [
        "not json",
        r#"{"answers":[{"id":5,"values":["bad"]}]}"#,
        r#"{"answers":[{"id":1,"values":["ok"]},{"id":1,"values":["bad"]}]}"#,
        r#"{"answers":[{"id":1,"values":["ok"]}],"op":"submit"}"#,
    ] {
        let mut a = Answers::default();
        assert!(a.append(&gaps, malformed).is_err() && a.len() == 0);
    }
    for (id, values) in [
        (1, vec!["line\nbad"]),
        (1, vec!["extra => row"]),
        (2, vec!["A"]),
        (3, vec!["blue"]),
        (3, vec!["red", "red"]),
        (4, vec!["one"]),
        (4, vec!["first|second"]),
    ] {
        let mut a = Answers::default();
        a.append(
            &gaps,
            &json!({"answers":[{"id":id,"values":values}]}).to_string(),
        )
        .unwrap();
        assert_eq!(a.len(), 0);
    }
    let mut a = Answers::default();
    a.append(&gaps,r#"```json
{"answers":[{"id":4,"values":["same","same"]},{"id":2,"values":["beta"]},{"id":1,"values":["value"]},{"id":3,"values":["blue","unknown"]}]}
```"#).unwrap();
    assert_eq!(a.len(), 3);
    let solved = Bank::parse(&a.combine("").unwrap())
        .unwrap()
        .solve(&gaps.map(|g| g.question));
    assert!(solved[0].as_ref().unwrap() == &["value"] && solved[1].as_ref().unwrap() == &["beta"]);
    assert!(solved[2].is_none() && solved[3].as_ref().unwrap() == &["same", "same"]);
}

fn fixture() -> (Repository, Assistant) {
    #[cfg(target_os = "linux")]
    crate::system::initialize(Path::new(":memory:")).unwrap();
    let mut repo = Repository::open(Path::new(":memory:")).unwrap();
    crate::populate(&mut repo).unwrap();
    let mut assistant = Assistant::new(Path::new(":memory:"));
    let task = repo.list().unwrap().remove(0);
    assistant.select(&mut repo, &task);
    (repo, assistant)
}

#[test]
fn only_encrypted_settings_persist_and_authorization_expires() {
    let (mut repo, mut a) = fixture();
    assert!(!a.controls.ai_enabled && repo.study_model().unwrap().is_none());
    a.controls.model = config(Protocol::Gemini, "https://example.invalid");
    a.controls.ai_enabled = true;
    a.action(&mut repo, Action::SaveModel).unwrap();
    let sealed = repo.study_model().unwrap().unwrap();
    assert!(!sealed.windows(KEY.len()).any(|w| w == KEY.as_bytes()));
    let task = repo.list().unwrap().remove(0);
    a.select(&mut repo, &task);
    assert!(a.controls.model.key == KEY && !a.controls.ai_enabled);
    a.action(&mut repo, Action::ForgetModel).unwrap();
    assert!(repo.study_model().unwrap().is_none() && repo.study_bank().unwrap().is_none());
    assert!(a.controls.model.key.is_empty());
}

fn preview(complete: bool) -> Event {
    Event::Quiz {
        status: "synthetic",
        review: vec!["1. row".into()],
        gaps: vec![gap(1, "new")],
        total: 1,
        filled: 0,
        sent: false,
        confirmed: false,
        can_submit: false,
        complete,
    }
}

#[test]
fn scan_demo_incomplete_and_disabled_never_start_a_model_job() {
    for (op, enabled, demo, complete) in [
        ("scan", true, false, true),
        ("fill", false, false, true),
        ("fill", true, false, false),
        ("assist", true, true, true),
    ] {
        let (mut repo, mut a) = fixture();
        a.controls.ai_enabled = enabled;
        a.controls.model = config(Protocol::Chat, "http://127.0.0.1:1");
        let (events, rx) = mpsc::channel();
        let (tx, commands) = mpsc::channel();
        a.session = Some(Session {
            tx,
            rx,
            demo,
            stop: Arc::default(),
        });
        a.quiz(&mut repo, op).unwrap();
        assert!(matches!(commands.try_recv(), Ok(Command::Quiz(_, _))));
        assert!(!a.request_ai || !complete);
        events.send(preview(complete)).unwrap();
        a.receive(&mut repo);
        assert!(!a.busy && a.model_job.is_none() && !a.can_submit && a.status == "synthetic");
    }
}

fn wait(a: &mut Assistant, repo: &mut Repository) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while a.busy {
        a.receive(repo);
        assert!(Instant::now() < deadline, "local exercise timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn offline_webview_fills_only_the_two_missing_rows_then_waits_for_confirmation() {
    let folder = tempfile::tempdir().unwrap();
    let (mut repo, mut a) = fixture();
    let (base, worker) = server(200, chat(SAMPLE));
    let draft = EXAMPLE.lines().step_by(2).collect::<Vec<_>>().join("\n");
    a.controls.bank = draft.clone();
    a.controls.model = config(Protocol::Chat, &base);
    a.controls.ai_enabled = true;
    // The page is built-in offline HTML. Only the assistant sees a simulated official session.
    let mut session = Session::launch(folder.path().join("demo"), "demo".into(), None).unwrap();
    session.demo = false;
    a.session = Some(session);
    a.pending_assist = true;
    a.busy = true;
    wait(&mut a, &mut repo);
    assert!(
        a.can_submit && !a.submitted && a.controls.gaps.is_empty(),
        "{}",
        a.status
    );
    assert_eq!((a.progress.filled, a.progress.total), (4, 4));
    assert_eq!(a.review.iter().filter(|s| s.starts_with("[AI]")).count(), 2);
    let body = worker.join().unwrap().body.to_string();
    assert!(!body.contains("Cargo") && !body.contains("十进制") && !body.contains("Rust"));
    assert!(body.contains("偶数") && body.contains("第一天"));
    assert!(a.controls.bank == draft && repo.study_bank().unwrap().is_none());
    a.action(&mut repo, Action::Submit).unwrap();
    wait(&mut a, &mut repo);
    let deadline = Instant::now() + Duration::from_secs(6);
    while !a.progress.confirmed && a.session.is_some() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
        a.receive(&mut repo);
    }
    assert!(a.submitted && a.progress.confirmed && !a.can_submit);
    a.action(&mut repo, Action::Close).unwrap();
    assert!(a.model_answers.is_none() && !a.controls.ai_enabled);
}
const SAMPLE: &str =
    r#"{"answers":[{"id":2,"values":["2","4"]},{"id":4,"values":["周一","周二"]}]}"#;
fn config(protocol: Protocol, base: &str) -> Config {
    Config {
        protocol,
        base: base.into(),
        model: "sample-model".into(),
        key: KEY.into(),
    }
}
struct Request {
    path: String,
    headers: String,
    body: Value,
}
fn server(status: u16, response: Value) -> (String, thread::JoinHandle<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&stream);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert!(reader.read_line(&mut headers).unwrap() > 0);
        }
        let path = headers.split_whitespace().nth(1).unwrap().to_owned();
        let headers = headers.to_ascii_lowercase();
        let length: usize = headers
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let body = serde_json::from_slice(&body).unwrap();
        let reply = response.to_string();
        let location = if status == 307 {
            "Location: /redirect\r\n"
        } else {
            ""
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status} Fixture\r\n{location}Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reply}",
            reply.len()
        );
        Request {
            path,
            headers,
            body,
        }
    });
    (base, worker)
}
fn chat(text: &str) -> Value {
    json!({"choices":[{"message":{"content":text},"finish_reason":"stop"}]})
}

#[test]
fn all_protocols_use_expected_routes_headers_payloads_and_final_text() {
    use Protocol::*;
    for protocol in Protocol::ALL {
        let (route, prompt_path, reply) = match protocol {
            Chat => ("/v1/chat/completions", "/messages/0/content", chat(SAMPLE)),
            AzureChat => (
                "/openai/v1/chat/completions",
                "/messages/0/content",
                chat(SAMPLE),
            ),
            Responses => (
                "/v1/responses",
                "/input",
                json!({"status":"completed", "output":[{"type":"reasoning"},{"type":"message","content":[{"type":"output_text","text":SAMPLE}]}]}),
            ),
            Anthropic => (
                "/v1/messages",
                "/messages/0/content",
                json!({"stop_reason":"end_turn", "content":[{"type":"thinking"},{"type":"text","text":SAMPLE}]}),
            ),
            Gemini => (
                "/v1beta/models/sample-model:generateContent",
                "/contents/0/parts/0/text",
                json!({"candidates":[{"finishReason":"STOP", "content":{"parts":[{"thought":true,"text":"ignored"},{"text":SAMPLE}]}}]}),
            ),
            OllamaChat => (
                "/api/chat",
                "/messages/0/content",
                json!({"done":true,"message":{"content":SAMPLE}}),
            ),
            OllamaGenerate => (
                "/api/generate",
                "/prompt",
                json!({"done":true,"response":SAMPLE}),
            ),
            DashScope => (
                "/api/v1/services/aigc/text-generation/generation",
                "/input/messages/0/content",
                json!({"output":chat(SAMPLE)}),
            ),
            Cohere => (
                "/v2/chat",
                "/messages/0/content",
                json!({"finish_reason":"COMPLETE", "message":{"content":[{"type":"text","text":SAMPLE}]}}),
            ),
            LmStudio => (
                "/api/v1/chat",
                "/input",
                json!({"output":[{"type":"reasoning"},{"type":"message","content":SAMPLE}]}),
            ),
        };
        let (base, worker) = server(200, reply);
        let c = config(protocol, &base);
        let answer = c
            .request(&protocol::client(), &c.endpoint().unwrap(), "sample")
            .unwrap();
        assert!(answer == SAMPLE);
        let req = worker.join().unwrap();
        assert_eq!(req.path, route);
        assert!(
            req.headers.starts_with("post ")
                && req.headers.contains("content-type: application/json")
        );
        let header = match protocol {
            Anthropic => {
                assert!(req.headers.contains("anthropic-version: 2023-06-01"));
                "x-api-key: "
            }
            Gemini => "x-goog-api-key: ",
            AzureChat => "api-key: ",
            _ => "authorization: bearer ",
        };
        assert!(req.headers.contains(&format!("{header}{KEY}")));
        assert!(req.headers.matches(KEY).count() == 1 && !req.body.to_string().contains(KEY));
        assert!(req.body.pointer(prompt_path).unwrap() == "sample");
        if protocol != Gemini {
            assert!(req.body["model"] == "sample-model");
        }
        if matches!(protocol, OllamaChat | OllamaGenerate) {
            assert!(req.body["stream"] == false && req.body["format"] == "json");
        }
        if matches!(protocol, Responses | LmStudio) {
            assert!(req.body["store"] == false);
        }
        if protocol == Anthropic {
            assert!(req.body["max_tokens"].is_number());
        }
    }
}

#[test]
fn rejects_remote_http_credentials_query_strings_and_bad_headers() {
    for bad in [
        "http://example.invalid/v1",
        "http://localhost.example.invalid",
        "http://127.0.0.1@example.invalid",
        "https://user:pwd@host.invalid/",
        "https://host.invalid/?key=bad",
        "https://host.invalid/#fragment",
        "file:///tmp/sample",
        "http://0.0.0.0/",
        "http://[::2]/",
    ] {
        assert!(config(Protocol::Chat, bad).endpoint().is_err());
    }
    for local in [
        "http://127.0.0.1:8080",
        "http://localhost:11434/api",
        "http://[::1]:1234",
    ] {
        assert!(config(Protocol::Chat, local).endpoint().unwrap().local);
    }
    let mut c = config(Protocol::Responses, "https://example.invalid/proxy/v1");
    assert_eq!(c.destination().unwrap(), "https://example.invalid");
    c.key.push('\n');
    assert!(c.endpoint().is_err());
    assert!(
        config(
            Protocol::Gemini,
            "https://example.invalid/v1/models/bad:generateContent"
        )
        .endpoint()
        .is_err()
    );
    for suffix in ["/proxy/v1/", "/proxy/v1/chat/completions/"] {
        let (base, worker) = server(200, chat(SAMPLE));
        let mut c = config(Protocol::Chat, &format!("{base}{suffix}"));
        c.key.clear();
        c.request(&protocol::client(), &c.endpoint().unwrap(), "test")
            .unwrap();
        let request = worker.join().unwrap();
        assert!(
            request.path == "/proxy/v1/chat/completions"
                && !request.headers.contains("authorization:")
        );
    }
}

#[test]
fn errors_are_redacted_and_redirects_and_incomplete_replies_are_rejected() {
    for (status, reply, expected) in [
        (307, chat(SAMPLE), "跳转"),
        (401, json!({"message":KEY}), "鉴权"),
        (429, json!({"error":SAMPLE}), "限流"),
        (503, json!({}), "暂不可用"),
        (
            200,
            json!({"choices":[{"message":{"content":SAMPLE},"finish_reason":"length"}]}),
            "完整答案",
        ),
        (200, json!({"error":KEY}), "完整答案"),
        (200, chat(&"x".repeat(1024 * 1024)), "过大"),
    ] {
        let (base, worker) = server(status, reply);
        let c = config(Protocol::Chat, &base);
        let error = c
            .request(&protocol::client(), &c.endpoint().unwrap(), "test")
            .unwrap_err();
        worker.join().unwrap();
        assert!(
            error.contains(expected)
                && !error.contains(KEY)
                && !error.contains(&base)
                && !error.contains(SAMPLE)
        );
    }
}
