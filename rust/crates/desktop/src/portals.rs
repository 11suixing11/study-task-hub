//! Multi-platform management. A single worker serializes profile access and the UI owns SQLite.
mod clock;
mod ui;
mod worker;

use crate::browser::portal::Job;
use chrono::Utc;
use eframe::egui;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use study_task_app::portal::Report;
use study_task_domain::platform_name;
use study_task_store::{PORTALS, Repository, Selection, StoreError, SyncBatch};
use worker::Work;

#[derive(Default)]
struct Model {
    id: String,
    names: BTreeMap<String, String>,
    checks: BTreeSet<String>,
    automatic: bool,
    search: String,
    status: String,
    busy: bool,
    confirm: bool,
    loaded: bool,
}
enum Action {
    Switch(String),
    Login,
    Catalog,
    Save,
    Sync,
    Pause,
    Clear,
    Stop,
}

pub(crate) struct Manager {
    base: PathBuf,
    pub(crate) open: bool,
    model: Model,
    selection: Selection,
    schedule: clock::Schedule,
    next: Instant,
    work: Option<Work>,
    cancelled: bool,
    summaries: BTreeMap<String, String>,
}
impl Manager {
    pub(crate) fn new(path: &Path, repo: &Repository) -> Result<Self, StoreError> {
        let now = Instant::now();
        let mut this = Self {
            base: path.parent().unwrap_or(Path::new(".")).to_path_buf(),
            open: false,
            model: Model::default(),
            selection: Selection::default(),
            schedule: clock::Schedule::new(now),
            next: now,
            work: None,
            cancelled: false,
            summaries: BTreeMap::new(),
        };
        this.reload(repo);
        if let Err(e) = this.switch(repo, PORTALS[0]) {
            this.model.id = PORTALS[0].into();
            this.model.status = e.to_string();
        }
        Ok(this)
    }
    pub(crate) fn reload(&mut self, repo: &Repository) {
        for &id in PORTALS {
            if let Err(e) = self.summary(repo, id) {
                self.summaries.insert(id.into(), e.to_string());
            }
        }
    }
    fn summary(&mut self, repo: &Repository, id: &str) -> Result<(), StoreError> {
        let sel = repo.portal_selection(id)?;
        let last = repo.portal_summary(id)?;
        if sel.keys.is_empty() && last.is_none() {
            self.summaries.remove(id);
        } else {
            self.summaries.insert(
                id.into(),
                format!(
                    "已选 {} 门  ·  {}  ·  {}",
                    sel.keys.len(),
                    if sel.automatic {
                        "每 30 分钟"
                    } else {
                        "手动同步"
                    },
                    last.as_deref().unwrap_or("尚未同步")
                ),
            );
        }
        Ok(())
    }
    fn switch(&mut self, repo: &Repository, id: &str) -> Result<(), StoreError> {
        if self.work.is_some() || !PORTALS.contains(&id) {
            return Ok(());
        }
        let sel = repo.portal_selection(id)?;
        self.model = Model {
            id: id.into(),
            checks: sel.keys.clone(),
            automatic: sel.automatic,
            names: repo.portal_names(id)?,
            status: self
                .summaries
                .get(id)
                .cloned()
                .unwrap_or_else(|| "请先登录官网，再读取课程。".into()),
            ..Default::default()
        };
        self.selection = sel;
        Ok(())
    }
    fn start(&mut self, ctx: &egui::Context, id: &str, job: Job, sel: Selection) {
        if self.work.is_some() || (job == Job::Sync && sel.keys.is_empty()) {
            return;
        }
        if job == Job::Sync {
            self.schedule.postpone(id, Instant::now());
        }
        self.cancelled = false;
        match Work::start(&self.base, id, job, sel, ctx) {
            Ok(w) => {
                self.model.busy = true;
                self.model.confirm = false;
                self.model.status = format!(
                    "{} · {}",
                    platform_name(id),
                    match job {
                        Job::Login => "请在官方窗口登录，完成后关闭该窗口",
                        Job::Catalog => "正在读取课程目录",
                        Job::Sync => "正在同步已选课程",
                        Job::Clear => "正在清除本平台登录",
                    }
                );
                self.work = Some(w);
            }
            Err(e) => self.model.status = e.into(),
        }
    }
    fn pause(
        &mut self,
        repo: &mut Repository,
        id: &str,
        saved: &Selection,
    ) -> Result<(), StoreError> {
        let mut paused = saved.clone();
        paused.automatic = false;
        let names = repo.portal_names(id)?;
        let new = repo.select_portal(id, &paused, &names, Utc::now())?;
        if self.model.id == id {
            self.model.automatic = false;
            self.selection = new;
        }
        self.summary(repo, id)
    }
    // Clearing a profile revokes its scheduled reads without deleting saved tasks.
    fn reset_access(&mut self, repo: &mut Repository, id: &str) -> Result<(), StoreError> {
        if !self.selection.keys.is_empty() || self.selection.automatic {
            let empty = Selection {
                revision: self.selection.revision,
                ..Default::default()
            };
            self.selection = repo.select_portal(id, &empty, &BTreeMap::new(), Utc::now())?;
        }
        self.model.names.clear();
        self.model.checks.clear();
        self.model.search.clear();
        self.model.automatic = false;
        self.model.loaded = false;
        self.summary(repo, id)
    }
    fn handle(
        &mut self,
        ctx: &egui::Context,
        repo: &mut Repository,
        action: Action,
    ) -> Result<bool, StoreError> {
        if let Some(w) = &self.work {
            if matches!(action, Action::Stop) && w.job != Job::Clear {
                self.cancelled = true;
                w.cancel();
                self.model.status = "正在停止，已保存的任务会保留".into();
            }
            return Ok(false);
        }
        if let Action::Switch(target) = action {
            self.switch(repo, &target)?;
            return Ok(false);
        }
        let id = self.model.id.clone();
        let active = repo.portal_selection(&id)?;
        if matches!(
            action,
            Action::Save | Action::Sync | Action::Clear | Action::Login
        ) && active != self.selection
        {
            self.switch(repo, &id)?;
            self.model.status = "选课已变化，请重新读取课程并核对".into();
            return Ok(false);
        }
        match action {
            Action::Pause => {
                self.pause(repo, &id, &active)?;
                self.model.status = "已关闭自动同步，保留选课和任务".into();
            }
            Action::Login | Action::Clear => {
                let login = matches!(action, Action::Login);
                if login {
                    self.model.loaded = false;
                    if active.automatic {
                        self.pause(repo, &id, &active)?;
                    }
                } else {
                    self.reset_access(repo, &id)?;
                }
                self.start(
                    ctx,
                    &id,
                    if login { Job::Login } else { Job::Clear },
                    self.selection.clone(),
                );
                return Ok(true);
            }
            Action::Catalog => {
                self.model.loaded = false;
                self.start(ctx, &id, Job::Catalog, active);
            }
            Action::Save => {
                if !self.model.loaded
                    || !self
                        .model
                        .checks
                        .iter()
                        .all(|k| self.model.names.contains_key(k))
                {
                    self.model.status = "请先刷新课程，确认要同步的范围".into();
                    return Ok(false);
                }
                let sel = Selection {
                    revision: self.selection.revision,
                    keys: self.model.checks.clone(),
                    automatic: self.model.automatic && !self.model.checks.is_empty(),
                };
                let names = self
                    .model
                    .names
                    .iter()
                    .filter(|(k, _)| sel.keys.contains(*k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                self.selection = repo.select_portal(&id, &sel, &names, Utc::now())?;
                self.model.automatic = self.selection.automatic;
                self.summary(repo, &id)?;
                self.model.status = "已取消选课，自动同步已关闭".into();
                self.start(ctx, &id, Job::Sync, self.selection.clone());
                return Ok(true);
            }
            Action::Sync => {
                if active.keys.is_empty() {
                    self.model.status = "请先读取课程并保存选课".into();
                } else if active.keys != self.model.checks
                    || active.automatic != self.model.automatic
                {
                    self.model.status = "选课或定时设置已变化，请先保存".into();
                } else {
                    self.start(ctx, &id, Job::Sync, active);
                }
            }
            Action::Stop | Action::Switch(_) => (),
        }
        Ok(false)
    }
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        repo: &mut Repository,
    ) -> Result<bool, StoreError> {
        if self.open
            && let Some(action) = ui::show(ctx, &mut self.model, &mut self.open)
        {
            let result = self.handle(ctx, repo, action);
            if let Err(e) = &result {
                self.model.status = e.to_string()
            }
            return result;
        }
        Ok(false)
    }
    fn complete(
        &mut self,
        repo: &mut Repository,
        w: Work,
        result: Result<Report, &'static str>,
    ) -> Result<bool, StoreError> {
        let id = &w.id;
        if self.cancelled {
            self.model.status = "已停止，保留原记录".into();
            return Ok(false);
        }
        if w.job == Job::Sync {
            let batch = match result {
                Ok(r) => r.batch,
                Err(e) => SyncBatch {
                    issue: Some(e),
                    failed_stage: Some("读取课程"),
                    ..Default::default()
                },
            };
            repo.record_portal(id, &w.sel, &batch, w.started, Utc::now())?;
            self.summary(repo, id)?;
            if let Some(issue) = batch.issue {
                let pause = w.sel.automatic
                    && matches!(issue, "需要重新登录" | "页面访问受限" | "请求过于频繁");
                if pause {
                    self.pause(repo, id, &w.sel)?;
                }
                let message = format!(
                    "{issue}，保留原任务{}",
                    if pause {
                        "，已暂停自动同步"
                    } else {
                        ""
                    }
                );
                self.summaries.insert(id.clone(), message.clone());
                self.model.status = format!("{} · {message}", platform_name(id));
                return Ok(true);
            }
            self.model.status = format!(
                "{} · {}",
                platform_name(id),
                self.summaries
                    .get(id)
                    .map_or("请核对同步结果", String::as_str)
            );
            return Ok(true);
        }
        match result {
            Err(e) => self.model.status = format!("{e}，已保存的任务保留"),
            Ok(_) if w.job == Job::Clear => {
                self.model.status = if cfg!(target_os = "android") {
                    "登录已隔离，旧缓存将在重启时清除，任务保留"
                } else {
                    "登录已清除，原任务保留"
                }
                .into()
            }
            Ok(r) => {
                if let Some(e) = r.batch.issue {
                    self.model.status = e.into();
                    return Ok(false);
                }
                let sel = repo.portal_selection(id)?;
                let fresh = w.job == Job::Login;
                self.model.loaded = true;
                self.model.search.clear();
                self.model.checks = sel
                    .keys
                    .iter()
                    .filter(|k| !fresh && r.catalog.contains_key(*k))
                    .cloned()
                    .collect();
                let unavailable = sel.keys.len() - self.model.checks.len();
                self.model.automatic = sel.automatic;
                self.selection = sel;
                self.model.names = r.catalog;
                let n = self.model.names.len();
                self.model.status = if fresh {
                    format!("读到 {n} 门课，请重新勾选并保存。自动同步默认关闭。")
                } else if unavailable > 0 {
                    format!("读到 {n} 门，原选课中有 {unavailable} 门未找到，保存前请核对")
                } else {
                    format!("读到 {n} 门课，请勾选后保存")
                };
            }
        }
        Ok(false)
    }
    pub(crate) fn tick(
        &mut self,
        ctx: &egui::Context,
        repo: &mut Repository,
    ) -> Result<bool, StoreError> {
        if let Some(w) = &mut self.work {
            ctx.request_repaint_after(Duration::from_millis(300));
            let Some(result) = w.poll() else {
                return Ok(false);
            };
            let w = self.work.take().expect("active worker");
            self.model.busy = false;
            let done = self.complete(repo, w, result);
            if let Err(e) = &done {
                self.model.status = e.to_string()
            }
            return done;
        }
        let now = Instant::now();
        if now >= self.next {
            self.next = now + Duration::from_secs(15);
            let mut enabled = Vec::new();
            for &id in PORTALS {
                let Ok(sel) = repo.portal_selection(id) else {
                    self.summaries
                        .insert(id.into(), "设置读取失败，已跳过同步".into());
                    continue;
                };
                let editing = self.open
                    && self.model.id == id
                    && (self.model.checks != sel.keys
                        || self.model.automatic != sel.automatic
                        || self.model.confirm);
                if sel.automatic && !sel.keys.is_empty() && !editing {
                    enabled.push(id)
                }
            }
            if let Some(id) = self.schedule.due(now, &enabled) {
                self.start(ctx, id, Job::Sync, repo.portal_selection(id)?);
                self.next = now;
            }
        }
        ctx.request_repaint_after(self.next.saturating_duration_since(now));
        Ok(false)
    }
    pub(crate) fn inbox(&mut self, ui: &mut egui::Ui, repo: &Repository) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("课程平台");
            if ui.link("管理登录与选课").clicked() {
                self.open = true;
            }
        });
        if self.summaries.is_empty() {
            crate::caption(
                ui,
                "学习通、雨课堂、长江雨课堂、中国大学 MOOC、学堂在线、智慧树、U 校园",
            );
        }
        let mut target = None;
        for (id, text) in &self.summaries {
            ui.horizontal_wrapped(|ui| {
                if ui.link(platform_name(id)).clicked() {
                    target = Some(id.clone())
                }
                crate::caption(ui, text);
            });
        }
        if let Some(id) = target {
            if let Err(e) = self.switch(repo, &id) {
                self.model.status = e.to_string()
            }
            self.open = true;
        }
        ui.separator();
    }
}
