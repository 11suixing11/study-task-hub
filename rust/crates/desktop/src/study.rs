//! Explicit, task-scoped study actions. The background importer never starts a lesson.
mod ai;
mod bank;
mod engine;
mod gaps;
mod quick;
#[cfg(test)]
mod tests;
mod ui;
mod worker;

use super::{BLUE, Dashboard, MUTED, RED, app, egui, system};

use chrono::Utc;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use study_task_domain::{Task, platform_name};
use study_task_store::{Repository, StudyProgress};
use ui::{Action, Controls, Info};
use worker::{Command, Event};

const EXAMPLE: &str = concat!(
    "十进制的 2 + 3 等于几？ => 5\n",
    "哪些是偶数？ => 2 | 4\n",
    "Rust 的包管理工具叫什么？ => Cargo\n",
    "按顺序填写一周的第一天和第二天（从周一开始） => [填空] 周一 | 周二"
);
const SCRIPTS: &str = concat!(
    include_str!("study/profiles.js"),
    "\n",
    include_str!("study/scan.js"),
    "\n",
    include_str!("study/act.js"),
    "\n",
    include_str!("study/media.js")
);

// Only the matched answers for this document cross the boundary. No library, WebMessage
// handler or web-provided code is sent to the host. Recheck location at execution time.
pub(crate) fn script(platform: &str, cmd: &Value, source: &str) -> String {
    let platform = json!(platform);
    let source = json!(source);
    format!(
        r#"(() => {{ 'use strict';
        if (location.href !== {source}) return {{status:'changed'}};
        {SCRIPTS}
        const p = profile({platform}), docs = documentsForStudy();
        if (blocked(docs,p)) return {{status:'blocked'}};
        const cmd = {cmd};
        if (['play','pause','tick'].includes(cmd.op)) return mediaStudy(docs,{{...p,next:cmd.suppressAdvance ? ":not(*)" : p.chapter}},cmd);
        return runStudy(docs,p,cmd);
    }})()"#
    )
}

struct Session {
    tx: mpsc::Sender<Command>,
    rx: mpsc::Receiver<Event>,
    stop: Arc<AtomicBool>,
    demo: bool,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
impl Session {
    fn launch(path: PathBuf, platform: String, url: Option<String>) -> Result<Self, &'static str> {
        let demo = url.is_none();
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::Builder::new()
            .name("study-classroom".into())
            .spawn(move || {
                if let Err(e) = worker::run(path, platform, url, flag, commands, events.clone()) {
                    let _ = events.send(Event::Error(e));
                }
            })
            .map_err(|_| "无法启动学习窗口")?;
        Ok(Self { tx, rx, stop, demo })
    }
}

#[derive(Default)]
pub(super) struct Assistant {
    profiles: PathBuf,
    task: Option<Task>,
    controls: Controls,
    session: Option<Session>,
    pending_assist: bool,
    busy: bool,
    can_submit: bool,
    submitted: bool,
    status: String,
    media: String,
    review: Vec<String>,
    saved: bool,
    active_quiz: bool,
    request_ai: bool,
    model_job: Option<ai::Job>,
    model_answers: Option<ai::Answers>,
    bank_unreadable: bool,
    progress: StudyProgress,
    last_write: Option<Instant>,
    storage_error: bool,
    dirty: bool,
    cache: Option<(String, i32, String)>,
}

fn same_task(a: &Task, b: &Task) -> bool {
    a.id == b.id && a.revision == b.revision && a.created_at_utc == b.created_at_utc
}

fn summary(v: &StudyProgress) -> String {
    let mut parts = Vec::new();
    if v.total > 0 {
        let label = if v.confirmed {
            "已收到回执"
        } else if v.sent {
            "已发出，待核实"
        } else {
            "已填"
        };
        parts.push(format!("{label} {}/{}", v.filled, v.total));
    }
    if v.duration > 0 {
        parts.push(format!("播放 {} / {} 秒", v.position, v.duration));
    }
    if v.chapters > 0 {
        parts.push(format!("已切换 {} 次", v.chapters));
    }
    parts.join(" · ")
}

impl Assistant {
    pub(super) fn new(path: &Path) -> Self {
        let profiles = if path == Path::new(":memory:") {
            std::env::temp_dir().join(format!("study-demo-{}", std::process::id()))
        } else {
            path.with_file_name("study-profiles")
        };
        Self {
            profiles,
            ..Default::default()
        }
    }
    pub(super) fn detail(&mut self, ui: &mut egui::Ui, repo: &Repository, t: &Task) {
        if self
            .cache
            .as_ref()
            .is_none_or(|(id, rev, _)| *id != t.id || *rev != t.revision)
        {
            let line = match repo.study_progress(t) {
                Ok(Some(v)) => summary(&v),
                Ok(None) => String::new(),
                Err(_) => "无法读取学习记录".into(),
            };
            self.cache = Some((t.id.clone(), t.revision, line));
        }
        if let Some((_, _, text)) = &self.cache
            && !text.is_empty()
        {
            ui.colored_label(BLUE, format!("本机记录 · {text}"));
        }
    }
    pub(super) fn show_for(
        &mut self,
        repo: &mut Repository,
        task: &Task,
    ) -> Result<(), &'static str> {
        // 助手在打开网页之前就可以编辑草稿，不能只检查 session。
        if self.task.as_ref().is_some_and(|open| same_task(open, task)) {
            return Ok(());
        }
        if self.task.is_some() || self.session.is_some() {
            return Err("学习助手已打开，请先核对草稿并关闭助手，再切换任务");
        }
        self.select(repo, task);
        Ok(())
    }
    pub(super) fn select(&mut self, repo: &mut Repository, task: &Task) {
        self.close(repo);
        self.task = Some(task.clone());
        self.status = if repo.link(task).is_ok_and(|v| v.is_some()) {
            "请先打开官网，进入题目或视频页后，再选择下方操作。"
        } else {
            "可先离线试用。使用官网前，请在任务编辑页添加链接。"
        }
        .into();
        self.controls = Controls::default();
        self.controls.rate = 1.;
        self.saved = false;
        self.storage_error = false;
        self.bank_unreadable = false;
        match ai::Config::load(repo) {
            Ok(Some(config)) => self.controls.model = config,
            Ok(None) => {}
            Err(message) => self.status = message.into(),
        }
        match repo
            .study_bank()
            .and_then(|v| v.map(|bytes| system::Local::open_bank(&bytes)).transpose())
        {
            Ok(Some(text)) => {
                self.controls.bank = text;
                self.saved = true;
            }
            Ok(None) => {}
            Err(_) => {
                self.bank_unreadable = true;
                self.status = "无法读取本机题库，原数据已保留。AI 补题已停用".into();
            }
        }
    }
    fn flush(&mut self, repo: &mut Repository) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if self.session.as_ref().is_some_and(|s| !s.demo)
            && let Some(t) = &self.task
        {
            self.progress.updated_at = Utc::now().timestamp();
            self.storage_error = repo.save_study_progress(t, &self.progress).is_err();
            self.last_write = Some(Instant::now());
            self.cache = None;
        }
    }
    fn clear_preview(&mut self) {
        self.can_submit = false;
        self.request_ai = false;
        self.model_job = None;
        self.model_answers = None;
        self.review.clear();
        self.controls.gaps.clear();
        self.controls.typed.clear();
    }
    fn cancel_quiz(&mut self) {
        self.pending_assist = false;
        self.controls.auto_fill = false;
        self.busy = false;
        self.active_quiz = false;
        self.clear_preview();
    }
    fn close(&mut self, repo: &mut Repository) {
        self.flush(repo);
        self.session = None;
        self.controls.ai_enabled = false;
        self.cancel_quiz();
        self.submitted = false;
        self.media.clear();
        self.last_write = None;
        self.progress = StudyProgress::default();
    }
    fn send(&mut self, repo: &mut Repository, cmd: Command) -> Result<(), &'static str> {
        let session = self.session.as_ref().ok_or("请先打开学习窗口")?;
        if session.tx.send(cmd).is_err() {
            self.close(repo);
            return Err("学习窗口已关闭");
        }
        Ok(())
    }
    fn quiz(&mut self, repo: &mut Repository, op: &'static str) -> Result<(), &'static str> {
        let demo = self.session.as_ref().ok_or("请先打开学习窗口")?.demo;
        let can_submit = std::mem::take(&mut self.can_submit);
        if self.submitted {
            return Err("已请求提交，请在页面核对回执");
        }
        if op == "submit"
            && (!can_submit || self.review.is_empty() || !self.controls.gaps.is_empty())
        {
            return Err("请先识别本页并核对答案");
        }
        let draft = if op == "refill" {
            if demo || self.review.is_empty() || self.controls.gaps.is_empty() {
                return Err("请先在官网读题，确认需要补充的题目");
            }
            // 校验失败保留输入。复核页面失败时，新增答案仍在未保存的本机草稿中。
            Some(gaps::extend_draft(
                &self.controls.bank,
                &self.controls.gaps,
                &self.controls.typed,
            )?)
        } else {
            None
        };
        // Only refill and the separate, confirmed submit use the temporary model answers.
        let base = if demo {
            EXAMPLE
        } else {
            draft.as_deref().unwrap_or(&self.controls.bank)
        };
        let reuse = !demo && matches!(op, "refill" | "submit");
        let text = if reuse && let Some(answers) = &self.model_answers {
            answers.combine(base)?
        } else {
            if op != "refill" {
                bank::Bank::parse(base)?;
            }
            base.to_owned()
        };
        if let Some(draft) = draft {
            self.controls.bank = draft;
        }
        self.dispatch_quiz(repo, op, text, reuse)?;
        self.request_ai = !demo
            && matches!(op, "assist" | "fill")
            && self.controls.ai_enabled
            && !self.bank_unreadable;
        Ok(())
    }

    fn dispatch_quiz(
        &mut self,
        repo: &mut Repository,
        op: &'static str,
        text: String,
        reuse: bool,
    ) -> Result<(), &'static str> {
        let answers = self.model_answers.take();
        self.clear_preview();
        if reuse {
            self.model_answers = answers;
        }
        self.send(repo, Command::Quiz(op, text))?;
        self.busy = true;
        self.active_quiz = true;
        self.status = "正在核对当前页面…".into();
        Ok(())
    }

    fn start_model(&mut self) {
        match ai::Job::start(
            &self.controls.model,
            &self.controls.bank,
            &self.controls.gaps,
        ) {
            Ok(job) => {
                self.status = format!("正在用 AI 补答 {} 道缺题，完成后将复核页面…", job.count);
                self.model_job = Some(job);
                self.busy = true;
                self.can_submit = false;
            }
            Err(e) => self.status = e.into(),
        }
    }

    fn poll_model(&mut self, repo: &mut Repository) -> Result<(), &'static str> {
        let Some(job) = &self.model_job else {
            return Ok(());
        };
        let testing = job.testing;
        let result = match job.poll() {
            Ok(None) => return Ok(()),
            Ok(Some(answers)) => Ok(answers),
            Err(message) => Err(message),
        };
        self.model_job = None;
        self.busy = false;
        let answers = result?;
        if testing {
            self.status = "模型连接成功，固定样题已通过".into();
            return Ok(());
        }
        if !self.controls.ai_enabled
            || !self.session.as_ref().is_some_and(|s| !s.demo)
            || self.submitted
            || self.controls.gaps.is_empty()
        {
            return Err("学习状态已变化，已丢弃 AI 答案");
        }
        let text = answers.combine(&self.controls.bank)?;
        self.model_answers = Some(answers);
        // The existing refill operation binds to the same document and compares every question.
        self.dispatch_quiz(repo, "refill", text, true)
    }

    fn action(&mut self, repo: &mut Repository, a: Action) -> Result<(), &'static str> {
        // 链接校验或启动失败时也要消耗本次勾选。
        let auto_fill = matches!(a, Action::Open | Action::Demo)
            && std::mem::take(&mut self.controls.auto_fill);
        let t = self.task.as_ref().ok_or("请先选择任务")?;
        match a {
            Action::Open | Action::Demo => {
                if self.session.is_some() {
                    return Err("请先关闭学习窗口");
                }
                let (platform, url) = if matches!(a, Action::Demo) {
                    ("demo".to_string(), None)
                } else {
                    if auto_fill && t.missing_from_platform() {
                        return Err("历史任务不能使用“打开即作答”");
                    }
                    if auto_fill && !t.active() {
                        return Err("已完成或已忽略的任务不能使用“打开即作答”");
                    }
                    let progress = repo
                        .study_progress(t)
                        .map_err(|_| "无法读取学习记录，请重新打开任务")?
                        .unwrap_or_default();
                    let pending = |p: &StudyProgress| p.sent && !p.confirmed;
                    if auto_fill && (pending(&self.progress) || pending(&progress)) {
                        return Err("提交已发出，回执待核实，请先到官网核对");
                    }
                    let url = app::read_link(repo, &system::Local, t)
                        .map_err(|_| "无法读取任务链接，请重新编辑")?
                        .ok_or("请先为任务添加官网链接")?;
                    app::official(&t.platform_id, &url).map_err(|_| "链接与任务平台不匹配")?;
                    self.progress = progress;
                    (t.platform_id.clone(), Some(url))
                };
                self.session = Some(Session::launch(
                    self.profiles.join(&platform),
                    platform,
                    url,
                )?);
                self.pending_assist = auto_fill;
                self.busy = true;
                self.status = "正在打开独立学习窗口…".into();
            }
            Action::Close => {
                self.close(repo);
                self.status = "学习窗口已关闭".into();
            }
            Action::CancelModel if self.model_job.is_some() => {
                self.model_job = None;
                self.busy = false;
                self.status = "已取消后续请求，已发出的响应会被丢弃".into();
            }
            _ if self.busy => return Err("当前操作尚未完成"),
            Action::CancelModel => return Err("当前没有 AI 请求"),
            Action::SaveModel | Action::ForgetModel | Action::TestModel
                if self.session.as_ref().is_some_and(|s| s.demo) =>
            {
                return Err("离线试用不修改模型配置");
            }
            Action::TestModel => {
                self.model_job = Some(ai::Job::test(&self.controls.model)?);
                self.busy = true;
                self.status = "正在用固定样题测试模型连接…".into();
            }
            Action::SaveModel => {
                self.controls.model.save(repo)?;
                self.status = "已加密保存模型配置，使用授权仅本次有效".into();
            }
            Action::ForgetModel => {
                repo.set_study_model(None).map_err(|_| "未能清除模型配置")?;
                self.controls.model = ai::Config::default();
                self.controls.ai_enabled = false;
                self.status = "已清除本机模型配置".into();
            }
            Action::Save | Action::Forget if self.session.as_ref().is_some_and(|s| s.demo) => {
                return Err("离线示例不修改本机题库");
            }
            Action::Save => {
                let text = &self.controls.bank;
                if bank::Bank::parse(text)?.len() == 0 {
                    return Err("题库为空，请输入题目或选择忘记题库");
                }
                let data = system::Local::seal_bank(text).map_err(|_| "未能保护本机题库")?;
                repo.set_study_bank(Some(&data)).map_err(|_| "题库未保存")?;
                self.saved = true;
                self.bank_unreadable = false;
                self.status = "已保存到本机受保护的题库".into();
            }
            Action::Forget => {
                repo.set_study_bank(None).map_err(|_| "未能移除本机题库")?;
                self.saved = false;
                self.bank_unreadable = false;
                self.controls.bank.clear();
                self.controls.query.clear();
                self.clear_preview();
                self.status = "已移除本机题库".into();
            }
            Action::Play => {
                self.send(repo, Command::Play(self.controls.rate, self.controls.next))?;
            }
            Action::Pause => self.send(repo, Command::Pause)?,
            Action::Scan => self.quiz(repo, "scan")?,
            Action::Fill => self.quiz(repo, "fill")?,
            Action::Submit => self.quiz(repo, "submit")?,
            Action::Supplement => self.quiz(repo, "refill")?,
        }
        Ok(())
    }

    fn receive(&mut self, repo: &mut Repository) {
        while let Some(s) = &self.session {
            let demo = s.demo;
            match s.rx.try_recv() {
                // 仅打开窗口时等待 Ready。重复或迟到的通知不能结束正在进行的答题。
                Ok(Event::Ready) if !self.busy || self.active_quiz || self.model_job.is_some() => {
                    continue;
                }
                Ok(Event::Ready) => {
                    self.busy = false;
                    if std::mem::take(&mut self.pending_assist) {
                        if let Err(message) = self.quiz(repo, "assist") {
                            self.cancel_quiz();
                            self.status = message.into();
                        }
                        continue;
                    }
                    self.status = if demo {
                        "离线示例就绪，可读题或播放两节短片。"
                    } else {
                        "请在学习窗口登录并打开作业或课程，再回这里操作。"
                    }
                    .into();
                }
                Ok(Event::Error(message)) => {
                    self.cancel_quiz();
                    self.status = message.into();
                }
                Ok(Event::Quiz {
                    status,
                    review,
                    gaps,
                    complete,
                    total,
                    filled,
                    can_submit,
                    sent,
                    confirmed,
                }) => {
                    let request_ai = std::mem::take(&mut self.request_ai) && self.active_quiz;
                    self.model_job = None;
                    self.status = if demo {
                        status.replace("官网", "示例页")
                    } else {
                        status.into()
                    };
                    self.pending_assist = false;
                    self.busy = false;
                    self.active_quiz = false;
                    self.review = review;
                    if let Some(answers) = &self.model_answers {
                        answers.annotate(&mut self.review);
                        if !sent {
                            self.status = format!(
                                "AI 补答 {} 题 · {}",
                                answers.len(),
                                answers.warning.unwrap_or(status)
                            );
                        }
                    }
                    self.controls.typed = vec![String::new(); gaps.len()];
                    self.controls.gaps = gaps;
                    self.submitted |= sent;
                    self.can_submit = can_submit
                        && complete
                        && !self.submitted
                        && total > 0
                        && !self.review.is_empty()
                        && self.controls.gaps.is_empty();
                    // A preview, failed scan or demo must never erase a previous record.
                    if !demo && filled > 0 && (!self.progress.sent || sent) {
                        self.progress.total = total;
                        self.progress.filled = filled;
                        self.progress.sent = sent;
                        self.progress.confirmed = confirmed;
                        self.dirty = true;
                        self.flush(repo);
                    }
                    if request_ai
                        && complete
                        && !demo
                        && !self.submitted
                        && !confirmed
                        && self.controls.ai_enabled
                        && !self.bank_unreadable
                        && !self.controls.gaps.is_empty()
                        && !self.review.is_empty()
                    {
                        self.start_model();
                    }
                }
                Ok(Event::Media {
                    status,
                    position,
                    duration,
                    advanced,
                }) => {
                    if advanced {
                        if self.model_job.is_some() {
                            self.busy = false;
                            self.status = "章节已切换，AI 补题已取消".into();
                        }
                        self.clear_preview();
                    }
                    self.media = if duration > 0 {
                        format!("{status} · {position} / {duration} 秒")
                    } else {
                        status.into()
                    };
                    if !demo && (duration > 0 || advanced) {
                        if duration > 0 {
                            self.progress.position = position.min(duration);
                            self.progress.duration = duration;
                        }
                        self.progress.chapters =
                            self.progress.chapters.saturating_add(u32::from(advanced));
                        self.dirty = true;
                        if advanced
                            || position >= duration
                            || status == "已暂停"
                            || self
                                .last_write
                                .is_none_or(|when| when.elapsed() >= Duration::from_secs(5))
                        {
                            self.flush(repo);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.busy || !self.review.is_empty() {
                        self.status = "学习窗口已关闭".into();
                    }
                    self.close(repo);
                    break;
                }
            }
        }
        if let Err(message) = self.poll_model(repo) {
            self.status = message.into();
        }
    }
}

impl Dashboard {
    // A minimized dashboard may still have a visible, playing lesson window.
    // Drain events in App::logic so progress and receipts do not depend on drawing.
    pub(super) fn poll_study(&mut self, ctx: &egui::Context) {
        let a = &mut self.study;
        let Some(task) = a.task.as_ref() else { return };
        // 验证任务后才能处理 Ready，否则过期窗口仍可能触发一次作答。
        let current = self.tasks.iter().any(|t| same_task(t, task));
        if !current {
            a.close(&mut self.repo);
            a.task = None;
            a.controls = Controls::default();
            self.error = "任务已更新，学习窗口已关闭。请核对后重新打开。".into();
            return;
        }
        a.receive(&mut self.repo);
        if a.session.is_some() || a.model_job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(160));
        }
    }

    pub(super) fn finish_study(&mut self) {
        // 退出时仍接收最后的播放记录和回执，但不再启动答题。
        self.study.pending_assist = false;
        self.study.request_ai = false;
        self.study.model_job = None;
        self.study.receive(&mut self.repo);
        self.study.close(&mut self.repo);
    }

    pub(super) fn study_window(&mut self, ctx: &egui::Context) {
        let a = &mut self.study;
        let Some(task) = a.task.as_ref() else { return };
        let mut open = true;
        let mut action = None;
        egui::Window::new("学习助手")
            .id(egui::Id::unique("study-assistant"))
            .collapsible(false)
            .resizable(false)
            .fade_in(false)
            .fade_out(false)
            .open(&mut open)
            .default_width((ctx.content_rect().width() - 24.).clamp(180., 548.))
            .max_width((ctx.content_rect().width() - 16.).max(180.))
            .constrain_to(ctx.content_rect().shrink(8.))
            .default_height((ctx.content_rect().height() - 82.).clamp(380., 650.))
            .default_pos(egui::pos2(
                if ctx.content_rect().width() < 820. {
                    8.
                } else {
                    36.
                },
                18.,
            ))
            .show(ctx, |ui| {
                let info = Info {
                    title: &task.title,
                    platform: platform_name(&task.platform_id),
                    linked: !self.demo
                        && !task.missing_from_platform()
                        && self.links.contains(&task.id),
                    running: a.session.is_some(),
                    demo: a.session.as_ref().is_some_and(|s| s.demo),
                    busy: a.busy,
                    model_busy: a.model_job.is_some(),
                    model_allowed: !self.demo && !a.bank_unreadable,
                    status: &a.status,
                    media: &a.media,
                    review: &a.review,
                    saved: a.saved,
                    can_submit: a.can_submit,
                    submitted: a.submitted,
                };
                action = a.controls.draw(ui, info);
                if a.storage_error {
                    ui.colored_label(RED, "本机记录未能保存，请刷新任务。");
                }
                if a.session.as_ref().is_some_and(|s| !s.demo) {
                    let line = summary(&a.progress);
                    if !line.is_empty() {
                        ui.colored_label(MUTED, line);
                    }
                }
            });
        if !open {
            a.close(&mut self.repo);
            a.task = None;
            a.controls = Controls::default();
        } else if let Some(action) = action
            && let Err(e) = a.action(&mut self.repo, action)
        {
            a.status = e.into();
        }
    }
}

#[cfg(test)]
mod assistant_entry_tests {
    use super::*;
    use study_task_domain::{Draft, Source, State};

    fn fixture() -> (Repository, Task, Assistant) {
        let path = Path::new(":memory:");
        let mut repo = Repository::open(path).unwrap();
        let task = repo
            .create(
                Draft {
                    title: "模拟任务".into(),
                    platform_id: "pta".into(),
                    ..Default::default()
                },
                Utc::now(),
            )
            .unwrap();
        (repo, task, Assistant::new(path))
    }

    fn check_blocked(repo: &mut Repository, a: &mut Assistant, reason: &str) {
        a.controls.auto_fill = true;
        let error = a.action(repo, Action::Open).unwrap_err();
        assert!(error.contains(reason));
        assert!(!a.controls.auto_fill && !a.pending_assist && !a.busy && a.session.is_none());

        // 普通打开先校验任务版本。合成的历史快照不在库中，必须在读链接前被拦截。
        let manual = a.action(repo, Action::Open).unwrap_err();
        if a.task.as_ref().unwrap().missing_from_platform() {
            assert_eq!(manual, "无法读取学习记录，请重新打开任务");
        } else {
            assert!(manual.contains("链接"));
        }
    }

    #[test]
    fn official_auto_fill_rejects_inactive_and_historical_tasks_once() {
        let (mut repo, mut task, mut a) = fixture();
        for state in [State::Completed, State::Ignored] {
            task = repo
                .change(
                    &task.id,
                    task.revision,
                    study_task_store::Change::SetState(state),
                    Utc::now(),
                )
                .unwrap();
            a.select(&mut repo, &task);
            check_blocked(&mut repo, &mut a, "已完成或已忽略");
        }
        task.state = State::Pending;
        task.source = Source::Pta;
        task.metadata.insert("PtaMissing".into(), true.into());
        a.select(&mut repo, &task);
        check_blocked(&mut repo, &mut a, "历史");
    }

    #[test]
    fn official_auto_fill_checks_both_current_and_stored_receipts() {
        let (mut repo, task, mut a) = fixture();
        a.select(&mut repo, &task);
        a.progress.sent = true;
        check_blocked(&mut repo, &mut a, "待核实");
        assert!(a.progress.sent && !a.progress.confirmed);

        a.progress = StudyProgress::default();
        let mut record = StudyProgress {
            total: 1,
            filled: 1,
            sent: true,
            updated_at: Utc::now().timestamp(),
            ..Default::default()
        };
        repo.save_study_progress(&task, &record).unwrap();
        check_blocked(&mut repo, &mut a, "待核实");
        record.confirmed = true;
        repo.save_study_progress(&task, &record).unwrap();
        a.controls.auto_fill = true;
        assert!(
            a.action(&mut repo, Action::Open)
                .unwrap_err()
                .contains("链接")
        );
        assert!(!a.controls.auto_fill && !a.pending_assist && a.session.is_none());
    }

    #[test]
    fn dashboard_reopening_preserves_the_draft_and_refuses_to_switch() {
        let (mut repo, task, mut a) = fixture();
        a.show_for(&mut repo, &task).unwrap();
        assert!(a.task.as_ref() == Some(&task));
        a.controls.bank = "未保存的模拟草稿".into();
        a.controls.auto_fill = true;
        a.show_for(&mut repo, &task).unwrap();

        let mut other = task.clone();
        other.id.push_str("-other");
        let error = a.show_for(&mut repo, &other).unwrap_err();
        assert!(error.contains("草稿") && error.contains("关闭"));
        let mut updated = task.clone();
        updated.revision += 1;
        assert!(a.show_for(&mut repo, &updated).is_err());
        assert!(a.task.as_ref() == Some(&task));
        assert!(a.controls.bank == "未保存的模拟草稿" && a.controls.auto_fill);
        assert!(repo.study_bank().unwrap().is_none());

        // 内部显式重选仍然重新载入本机题库。
        a.select(&mut repo, &task);
        assert!(a.controls.bank.is_empty() && !a.controls.auto_fill);
    }

    #[test]
    fn dashboard_reopening_keeps_the_current_learning_window() {
        let (mut repo, task, mut a) = fixture();
        a.show_for(&mut repo, &task).unwrap();
        let (tx, _commands) = mpsc::channel();
        let (_events, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        a.session = Some(Session {
            tx,
            rx,
            stop: stop.clone(),
            demo: false,
        });
        a.show_for(&mut repo, &task).unwrap();
        assert!(a.session.is_some() && !stop.load(Ordering::Acquire));
    }
}
