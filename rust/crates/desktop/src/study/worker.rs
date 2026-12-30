use super::{bank::Bank, engine::Engine, gaps::Gap};
use crate::browser::classroom::Page;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};

pub(super) enum Command {
    Quiz(&'static str, String),
    Play(f64, bool),
    Pause,
}

pub(super) enum Event {
    Ready,
    Quiz {
        status: &'static str,
        review: Vec<String>,
        gaps: Vec<Gap>,
        complete: bool,
        total: u32,
        filled: u32,
        can_submit: bool,
        sent: bool,
        confirmed: bool,
    },
    Media {
        status: &'static str,
        position: u32,
        duration: u32,
        advanced: bool,
    },
    Error(&'static str),
}

type Response = Result<Value, &'static str>;

const RENDER: Duration = Duration::from_millis(350);
const POLL: Duration = Duration::from_millis(300);
const TIMEOUT: Duration = Duration::from_secs(4);
const TICK: Duration = Duration::from_millis(800);
const LOAD_TICKS: u8 = 6;
const RETRY_TICKS: u8 = 2;

struct ReceiptTimer {
    due: Instant,
    deadline: Instant,
}

impl ReceiptTimer {
    fn new(now: Instant) -> Self {
        Self {
            due: now + POLL,
            deadline: now + TIMEOUT,
        }
    }

    fn poll(
        &mut self,
        now: Instant,
        check: impl FnOnce() -> Result<(&'static str, bool), &'static str>,
    ) -> Option<&'static str> {
        if now >= self.deadline {
            return Some("提交已发出，尚未收到明确回执，请在官网核对");
        }
        if now < self.due {
            return None;
        }
        match check() {
            Ok((status, true)) => Some(status),
            Ok((_, false)) => {
                self.due = now + POLL;
                None
            }
            Err(_) => Some("提交已发出，无法读取回执，请在官网核对"),
        }
    }
}

#[derive(Default)]
struct Quiz {
    engine: Engine,
    receipt: Option<(Bank, ReceiptTimer)>,
}

impl Quiz {
    fn result(&self, status: &'static str) -> Event {
        Event::Quiz {
            status,
            review: self.engine.review.clone(),
            gaps: self.engine.gaps(),
            complete: self.engine.complete(),
            total: self.engine.total,
            filled: self.engine.filled,
            can_submit: self.engine.can_submit(),
            sent: self.engine.sent,
            confirmed: self.engine.confirmed,
        }
    }

    fn start(
        &mut self,
        op: &str,
        text: &str,
        execute: impl FnMut(Value) -> Response,
    ) -> Option<Event> {
        if self.receipt.is_some() {
            return Some(Event::Error("正在核对上次提交，请稍候"));
        }
        if !matches!(op, "scan" | "fill" | "assist" | "refill" | "submit") {
            return Some(Event::Error("无法识别答题操作"));
        }
        let bank = match Bank::parse(text) {
            Ok(bank) => bank,
            Err(message) => return Some(Event::Error(message)),
        };
        let status = match self.engine.run(op, &bank, execute) {
            Ok(status) => status,
            Err(message) => return Some(Event::Error(message)),
        };
        if op == "submit" && self.engine.sent && !self.engine.confirmed {
            // Keep the sent record even when the user closes before confirmation.
            self.receipt = Some((bank, ReceiptTimer::new(Instant::now())));
        }
        Some(self.result(status))
    }

    fn poll(&mut self, now: Instant, execute: impl FnMut(Value) -> Response) -> Option<Event> {
        let (bank, timer) = self.receipt.as_mut()?;
        let status = timer.poll(now, || {
            let status = self.engine.run("receipt", bank, execute)?;
            Ok((status, self.engine.confirmed))
        })?;
        self.receipt = None;
        Some(self.result(status))
    }
}

struct Playback {
    rate: f64,
    next: bool,
    due: Option<Instant>,
    switching: bool,
    remaining: u8,
    missed: u8,
}

impl Playback {
    fn new(rate: f64, next: bool) -> Self {
        Self {
            rate,
            next,
            due: None,
            switching: false,
            remaining: LOAD_TICKS,
            missed: 0,
        }
    }

    fn request(&mut self, op: &str, execute: impl FnOnce(Value) -> Response) -> Event {
        // 只有明确可继续的响应才会安排下一次检查。
        self.due = None;
        if !self.rate.is_finite() || self.rate <= 0.0 {
            return Event::Error("播放倍速无效");
        }
        let mut request = json!({
            "op": op, "rate": self.rate,
            "next": self.next && op != "pause",
            "suppressAdvance": self.switching,
        });
        if op == "tick" && self.missed > 0 {
            request["recover"] = Value::Bool(true);
        }
        // 换源时仍允许连播，只禁止在旧页面再次点击下一章。
        let loading = self.switching && op == "tick" && self.remaining > 0;
        let Ok(reply) = execute(request) else {
            return Event::Error("无法操作当前页面的播放器");
        };
        let state = reply["status"].as_str().unwrap_or_default();
        // Only the browser adapter can report a temporary loss of observation.
        // Do not retry commands or turn a closed/changed page into a loading page.
        if state == "unavailable" {
            if op != "tick" || self.remaining == 0 || (!loading && self.missed >= RETRY_TICKS) {
                return Event::Error("无法读取播放器，请恢复学习窗口并检查页面");
            }
            self.missed += 1;
            self.remaining -= 1;
            self.due = Some(Instant::now() + TICK);
            return Event::Media {
                status: "暂未收到播放器响应",
                position: 0,
                duration: 0,
                advanced: false,
            };
        }
        self.missed = 0;
        let (status, again) = match state {
            "playing" => {
                self.switching = false;
                self.remaining = LOAD_TICKS;
                ("正在播放", true)
            }
            "next" if op == "tick" && self.next && !self.switching => {
                self.switching = true;
                self.remaining = LOAD_TICKS;
                ("正在加载下一章", true)
            }
            "starting" | "missing" | "ended" if loading => {
                self.remaining -= 1;
                ("正在加载下一章", true)
            }
            "starting" if self.remaining > 0 => {
                self.remaining -= 1;
                ("正在启动播放", true)
            }
            "paused" => ("已暂停", false),
            "ended" => ("播放已结束", false),
            "blocked" => ("播放受阻，请在官网检查登录或验证", false),
            "changed" => return Event::Error("播放页面或媒体来源已变化，请重新检查"),
            "ambiguous" => ("检测到多个播放器，请手动选择", false),
            "missing" => ("未找到可见播放器", false),
            "starting" => ("播放启动超时，请手动检查", false),
            _ => return Event::Error("播放状态异常，已停止自动操作"),
        };
        if again && op != "pause" {
            self.due = Some(Instant::now() + TICK);
        }
        let advanced = state == "next";
        Event::Media {
            status,
            position: reply["position"].as_f64().unwrap_or_default() as u32,
            duration: reply["duration"].as_f64().unwrap_or_default() as u32,
            advanced,
        }
    }
}

struct SubmitGuard {
    allowed: bool,
    review_scan: bool,
    assist: bool,
}

impl SubmitGuard {
    fn new(command: Option<&Command>) -> Self {
        Self {
            allowed: matches!(command, Some(Command::Quiz("submit", _))),
            review_scan: matches!(command, Some(Command::Quiz("submit" | "refill", _))),
            assist: matches!(command, Some(Command::Quiz("assist", _))),
        }
    }

    fn prepare(
        &mut self,
        request: &mut Value,
        stop: &AtomicBool,
        step: impl FnMut() -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        if request["op"] == "scan" {
            // 补填和提交沿用预览文档。打开即作答先绑定文档，等渲染后再复核。
            if self.review_scan {
                request["review"] = Value::Bool(true);
                if self.assist {
                    return Self::wait_for_render(stop, step);
                }
            } else if self.assist {
                self.review_scan = true;
            }
            return Ok(());
        }
        if request["op"] != "submit" {
            return Ok(());
        }
        if !std::mem::take(&mut self.allowed) {
            return Err("本次操作未授权提交");
        }
        Self::wait_for_render(stop, step)
    }

    fn wait_for_render(
        stop: &AtomicBool,
        mut step: impl FnMut() -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let start = Instant::now();
        while !stop.load(Ordering::Acquire) {
            if start.elapsed() >= RENDER {
                return Ok(());
            }
            step()?;
        }
        Err("操作已取消")
    }
}

pub(super) fn run(
    path: PathBuf,
    platform: String,
    url: Option<String>,
    stop: Arc<AtomicBool>,
    rx: Receiver<Command>,
    tx: Sender<Event>,
) -> Result<(), &'static str> {
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let page = &mut Page::open(&path, &platform, url.as_deref(), &stop)
        .map_err(|_| "学习窗口未能加载，请检查系统网页组件或页面状态后重试")?;
    if stop.load(Ordering::Acquire) || tx.send(Event::Ready).is_err() {
        return Ok(());
    }
    let mut quiz = Quiz::default();
    let mut playback = Playback::new(1.0, false);
    while !stop.load(Ordering::Acquire) {
        page.step(&stop).map_err(|_| "学习页面已断开")?;
        let command = match rx.try_recv() {
            Ok(command) => Some(command),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => break,
        };
        // 授权限于本条命令，回执查询和普通填充均不能发出提交。
        let mut guard = SubmitGuard::new(command.as_ref());
        let execute = |mut request: Value| {
            guard.prepare(&mut request, &stop, || {
                page.step(&stop).map_err(|_| "学习页面已断开")?;
                Ok(())
            })?;
            if stop.load(Ordering::Acquire) {
                return Err("操作已取消");
            }
            page.execute(&request, &stop).map_err(|_| "页面操作未完成")
        };
        let now = Instant::now();
        let event = match command {
            Some(Command::Quiz(op, text)) => quiz.start(op, &text, execute),
            Some(Command::Play(rate, next)) => {
                playback = Playback::new(rate, next);
                Some(playback.request("play", execute))
            }
            Some(Command::Pause) => {
                playback = Playback::new(1.0, false);
                Some(playback.request("pause", execute))
            }
            None if playback.due.is_some_and(|due| now >= due) => {
                Some(playback.request("tick", execute))
            }
            None => quiz.poll(now, execute),
        };
        if event.is_some_and(|event| tx.send(event).is_err()) {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "playback_tests.rs"]
mod playback_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_reviews_the_previous_document_but_scan_and_fill_do_not() {
        let bank = Bank::parse("合成校验题 => 树叶").unwrap();
        let mut engine = Engine::default();
        let stop = AtomicBool::new(false);
        for op in ["scan", "fill", "submit"] {
            let mut guard = SubmitGuard::new(Some(&Command::Quiz(op, String::new())));
            let mut scans = 0;
            let result = engine.run(op, &bank, |mut request| {
                let ready = guard.prepare(&mut request, &stop, || Err("合成测试中止提交"));
                if request["op"] == "scan" {
                    scans += 1;
                    let expected = (op == "submit").then_some(Value::Bool(true));
                    assert_eq!(request.get("review"), expected.as_ref());
                } else {
                    assert!(request.get("review").is_none());
                }
                ready?;
                match request["op"].as_str() {
                    Some("scan") => Ok(json!({
                        "status": "scanned", "complete": true,
                        "questions": [{"stem":"合成校验题","kind":"text","options":[]}]
                    })),
                    Some("fill") => Ok(json!({"status":"filled","count":1})),
                    _ => unreachable!(),
                }
            });
            assert_eq!(scans, 1);
            assert_eq!(result.is_err(), op == "submit");
            assert!(!guard.allowed);
        }
    }

    #[test]
    fn assist_rechecks_after_a_cancellable_wait_and_refill_reviews_immediately() {
        let stop = AtomicBool::new(false);
        for op in ["assist", "refill"] {
            let mut guard = SubmitGuard::new(Some(&Command::Quiz(op, String::new())));
            let mut first = json!({"op": "scan"});
            guard.prepare(&mut first, &stop, || unreachable!()).unwrap();
            let expected = (op == "refill").then_some(Value::Bool(true));
            assert_eq!(first.get("review"), expected.as_ref());

            if op == "assist" {
                let mut second = json!({"op": "scan"});
                let ready = guard.prepare(&mut second, &stop, || {
                    stop.store(true, Ordering::Release);
                    Ok(())
                });
                assert_eq!(ready, Err("操作已取消"));
                assert_eq!(second["review"], true);
                stop.store(false, Ordering::Release);
            }

            let mut submit = json!({"op": "submit"});
            assert_eq!(
                guard.prepare(&mut submit, &stop, || unreachable!()),
                Err("本次操作未授权提交")
            );
        }
    }

    #[test]
    fn assist_forwards_original_gaps_and_refill_refreshes_the_result() {
        let mut quiz = Quiz::default();
        let questions = json!([
            {"stem":"合成校验题","kind":"text","options":[]},
            {"stem":"合成顺序题","kind":"blanks","options":[],"slots":["第1空","第2空","第3空"]}
        ]);
        let draft = "合成校验题 => 树叶";
        let extended = "合成校验题 => 树叶\n合成顺序题 => [填空] 乙 | 甲 | 甲";
        for (op, text, count, answers) in [
            ("assist", draft, 1, json!([["树叶"], null])),
            ("refill", extended, 2, json!([["树叶"], ["乙", "甲", "甲"]])),
        ] {
            let mut scans = 0;
            let mut fills = 0;
            let event = quiz.start(op, text, |request| match request["op"].as_str() {
                Some("scan") => {
                    scans += 1;
                    Ok(json!({"status":"scanned", "complete":true, "questions":questions}))
                }
                Some("fill") => {
                    fills += 1;
                    assert!(request["expected"] == questions);
                    assert!(request["answers"] == answers);
                    Ok(json!({"status":"filled", "count":count}))
                }
                _ => unreachable!(),
            });
            let Some(Event::Quiz {
                gaps,
                total: 2,
                filled,
                can_submit,
                sent: false,
                confirmed: false,
                ..
            }) = event
            else {
                panic!("未收到预期的答题结果");
            };
            assert_eq!(scans, if op == "assist" { 2 } else { 1 });
            assert_eq!(fills, 1);
            assert_eq!(filled, count);
            assert_eq!(can_submit, op == "refill");
            assert!(quiz.receipt.is_none());
            if op == "assist" {
                assert_eq!(gaps.len(), 1);
                assert_eq!(gaps[0].number, 2);
                assert!(gaps[0].question == questions[1]);
            } else {
                assert!(gaps.is_empty());
            }
        }
    }

    #[test]
    fn cancellation_consumes_submit_permission() {
        let stop = AtomicBool::new(false);
        let mut guard = SubmitGuard::new(Some(&Command::Quiz("submit", String::new())));
        let mut submit = json!({"op": "submit"});
        let result = guard.prepare(&mut submit, &stop, || {
            stop.store(true, Ordering::Release);
            Ok(())
        });
        assert!(result.is_err());
        stop.store(false, Ordering::Release);
        assert!(
            guard
                .prepare(&mut submit, &stop, || unreachable!())
                .is_err()
        );
    }

    #[test]
    fn receipt_is_internal_and_sent_does_not_imply_confirmed() {
        let mut quiz = Quiz::default();
        assert!(matches!(
            quiz.start("receipt", "", |_| unreachable!()),
            Some(Event::Error(_))
        ));
        quiz.engine.sent = true;
        assert!(matches!(
            quiz.result("待核对"),
            Event::Quiz {
                sent: true,
                confirmed: false,
                ..
            }
        ));
    }

    #[test]
    fn receipt_requires_confirmation_and_stops_at_deadline() {
        let start = Instant::now();
        let mut timer = ReceiptTimer::new(start);
        let due = start + POLL;
        assert_eq!(timer.poll(start, || unreachable!()), None);
        assert_eq!(timer.poll(due, || Ok(("待核对", false))), None);
        assert_eq!(timer.poll(due, || unreachable!()), None);
        assert_eq!(
            timer.poll(due + POLL, || Ok(("已确认", true))),
            Some("已确认")
        );
        let mut timer = ReceiptTimer::new(start);
        assert!(timer.poll(start + TIMEOUT, || unreachable!()).is_some());
        assert!(
            ReceiptTimer::new(start)
                .poll(due, || Err("读取失败"))
                .is_some()
        );
    }

    fn tick(player: &mut Playback, status: &str) -> Event {
        player.request("tick", |request| {
            assert_eq!(request["op"], "tick");
            Ok(json!({"status": status}))
        })
    }

    #[test]
    fn explicit_play_and_terminal_states() {
        let mut player = Playback::new(1.25, true);
        assert!(player.due.is_none());
        for status in [
            "paused",
            "blocked",
            "missing",
            "ambiguous",
            "ended",
            "unknown",
        ] {
            let event = player.request("play", |request| {
                assert_eq!(
                    request,
                    json!({"op": "play", "rate": 1.25, "next": true, "suppressAdvance": false})
                );
                Ok(json!({"status": "playing", "position": 4.8, "duration": 90}))
            });
            assert!(matches!(
                event,
                Event::Media {
                    position: 4,
                    duration: 90,
                    advanced: false,
                    ..
                }
            ));
            assert!(player.due.is_some());
            tick(&mut player, status);
            assert!(player.due.is_none());
        }
        tick(&mut player, "next");
        assert!(player.due.is_some());
        player.request("pause", |request| {
            assert_eq!(request["next"].as_bool(), Some(false));
            Ok(json!({"status": "playing"}))
        });
        assert!(player.due.is_none());
    }

    #[test]
    fn chapter_loading_shares_one_retry_limit() {
        let mut player = Playback::new(1.0, true);
        assert!(matches!(
            tick(&mut player, "next"),
            Event::Media { advanced: true, .. }
        ));
        for index in 0..LOAD_TICKS {
            let event = player.request("tick", |request| {
                assert_eq!(request["next"].as_bool(), Some(true));
                assert_eq!(request["suppressAdvance"].as_bool(), Some(true));
                match index % 3 {
                    0 => Ok(json!({"status": "unavailable"})),
                    1 => Ok(json!({"status": "missing"})),
                    _ => Ok(json!({"status": "ended"})),
                }
            });
            assert!(matches!(
                event,
                Event::Media {
                    advanced: false,
                    ..
                }
            ));
            assert!(player.due.is_some());
        }
        assert!(matches!(
            player.request("tick", |_| Ok(json!({"status": "unavailable"}))),
            Event::Error(_)
        ));
        assert!(player.due.is_none());
    }

    #[test]
    fn switching_respects_pause_and_rearms_advance_only_after_playing() {
        for status in ["paused", "blocked", "ambiguous"] {
            let mut player = Playback::new(1.0, true);
            tick(&mut player, "next");
            tick(&mut player, status);
            assert!(player.due.is_none());
        }
        let mut player = Playback::new(1.0, true);
        tick(&mut player, "next");
        tick(&mut player, "starting");
        tick(&mut player, "playing");
        player.request("tick", |request| {
            assert_eq!(request["next"].as_bool(), Some(true));
            assert_eq!(request["suppressAdvance"].as_bool(), Some(false));
            Ok(json!({"status": "playing"}))
        });
        assert!(player.due.is_some());
    }
}
