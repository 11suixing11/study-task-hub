mod artwork;
mod demo;
mod inbox;
mod management;
mod panel;
mod portals;
mod presets;
mod quiet;
use std::time::{Duration, Instant};
use study_task_app::{self as app, Address};
#[cfg(target_os = "windows")]
mod browser;
#[cfg(target_os = "linux")]
#[path = "browser/linux.rs"]
mod browser;
#[cfg(target_os = "android")]
#[path = "browser/android.rs"]
mod browser;
mod editor;
mod study;
#[cfg(target_os = "windows")]
mod system;
#[cfg(target_os = "linux")]
#[path = "system/linux.rs"]
mod system;
#[cfg(target_os = "android")]
#[path = "system/android.rs"]
mod system;
mod timeline;
mod view;
use chrono::{Local, TimeDelta, Utc};
use editor::Editor;
use eframe::egui::{self, Color32, RichText, Ui};
use management::Management;
use std::path::Path;
use study_task_domain::*;
use study_task_store::{Change, Repository, StoreError};

const INK: Color32 = Color32::from_rgb(50, 56, 93);
const MUTED: Color32 = Color32::from_rgb(96, 106, 141);
const BLUE: Color32 = Color32::from_rgb(75, 87, 191);
const ACCENT: Color32 = Color32::from_rgb(143, 164, 247);
const PALE: Color32 = Color32::from_rgb(231, 236, 255);
const LINE: Color32 = Color32::from_rgb(225, 230, 246);
const RED: Color32 = Color32::from_rgb(179, 65, 69);
const GREEN: Color32 = Color32::from_rgb(19, 116, 94);
const AMBER: Color32 = Color32::from_rgb(155, 95, 14);
const PAPER: Color32 = Color32::from_rgb(247, 248, 255);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum MobilePage {
    #[default]
    Tasks,
    Filters,
    Detail,
}

pub struct Dashboard {
    mobile_page: MobilePage,
    artwork: artwork::Artwork,
    repo: Repository,
    tasks: Vec<Task>,
    filter: Filter,
    selected: String,
    reveal_selection: bool,
    editor: Option<Editor>,
    edit_conflict: bool,
    management: Management,
    error: String,
    demo: bool,
    panel: panel::Panel,
    study: study::Assistant,
    study_preview_pending: bool,
    notify: bool,
    notifier: system::Notifier,
    next: Instant,
    states: std::collections::HashMap<String, String>,
    links: std::collections::HashSet<String>,
}
impl Dashboard {
    pub fn open(ctx: &egui::Context, path: &Path, demo: bool) -> Result<Self, StoreError> {
        system::initialize(if demo { Path::new(":memory:") } else { path })?;
        view::theme(ctx);
        let mut repo = Repository::open(if demo { Path::new(":memory:") } else { path })?;
        if demo {
            populate(&mut repo)?;
        }
        let tasks = repo.list()?;
        Ok(Self {
            mobile_page: MobilePage::Tasks,
            artwork: artwork::Artwork::new(ctx),
            panel: panel::Panel::new(path, &repo)?,
            study: study::Assistant::new(path),
            study_preview_pending: false,
            notify: repo.notifications()?,
            notifier: Default::default(),
            next: Instant::now(),
            states: repo.delivery_states()?,
            links: repo.linked_ids()?,
            repo,
            tasks,
            filter: Filter::default(),
            selected: String::new(),
            reveal_selection: false,
            editor: None,
            edit_conflict: false,
            management: Management::default(),
            error: String::new(),
            demo,
        })
    }
    /// Wait for the demo import and filtering to establish the visible selection.
    pub fn simulate_study(&mut self) {
        self.study_preview_pending = self.demo;
    }
    /// Request a synthetic import for the in-memory preview only.
    pub fn simulate_pta(&mut self) {
        if self.demo {
            self.panel.simulation = Some(demo::Scenario::Full);
        }
    }
    /// Open the platform picker without starting a login or a sync.
    pub fn show_platforms(&mut self) {
        if !self.demo {
            self.panel.portals.open = true;
        }
    }
    pub fn simulate_partial(&mut self) {
        if self.demo {
            self.panel.simulation = Some(demo::Scenario::Partial);
            self.panel.inbox_open = true;
        }
    }
    fn refresh(&mut self) {
        match self.repo.linked_ids() {
            Ok(ids) => self.links = ids,
            Err(e) => self.error = e.to_string(),
        }
        match self.repo.delivery_states() {
            Ok(v) => self.states = v,
            Err(e) => self.error = e.to_string(),
        }
        match self.repo.list() {
            Ok(tasks) => self.tasks = tasks,
            Err(e) => self.error = e.to_string(),
        }
    }
    fn finish(&mut self, result: Result<Task, StoreError>) {
        self.edit_conflict = matches!(result, Err(StoreError::EditConflict));
        match result {
            Ok(t) => {
                self.selected = t.id;
                self.reveal_selection = true;
                self.error.clear();
                self.editor = None;
                self.refresh();
            }
            Err(e) => {
                self.error = if self.edit_conflict {
                    "同一字段已被更新，当前草稿已保留。".into()
                } else {
                    e.to_string()
                };
                self.refresh();
            }
        }
    }
    fn editor_for(repo: &Repository, t: &Task) -> Result<Editor, StoreError> {
        let mut edit = Editor::new(Some(t), "");
        match app::read_link(repo, &system::Local, t) {
            Ok(Some(v)) => {
                edit.previous = v.clone();
                edit.address = v;
            }
            Err(StoreError::Conflict) => return Err(StoreError::Conflict),
            Err(_) => edit.unreadable = true,
            Ok(None) => (),
        }
        Ok(edit)
    }
    fn reload_editor(&mut self) {
        if !self.edit_conflict {
            return;
        }
        let Some(base) = self.editor.as_ref().and_then(|e| e.original.as_ref()) else {
            return;
        };
        let result = self.repo.list().and_then(|tasks| {
            let latest = tasks
                .iter()
                .find(|t| t.id == base.id && t.created_at_utc == base.created_at_utc)
                .ok_or(StoreError::Conflict)?;
            Self::editor_for(&self.repo, latest)
        });
        match result {
            Ok(editor) => {
                self.editor = Some(editor);
                self.edit_conflict = false;
                self.error.clear();
            }
            Err(e) => self.error = format!("{e}，当前草稿已保留"),
        }
        self.refresh();
    }
    fn save(&mut self) {
        self.save_editor(false);
    }
    fn save_editor(&mut self, resolved: bool) {
        let Some(editor) = &self.editor else { return };
        if resolved && (!self.edit_conflict || editor.original.is_none()) {
            return;
        }
        let draft = match editor.draft() {
            Ok(d) => d,
            Err(e) => {
                self.error = e.into();
                return;
            }
        };
        let address = if editor.address == editor.previous {
            Address::Keep
        } else {
            Address::Set(&editor.address)
        };
        let base = editor.original.as_ref();
        let now = Utc::now();
        let result = if resolved {
            app::save_resolved(&mut self.repo, &system::Local, base, draft, address, now)
        } else {
            app::save(&mut self.repo, &system::Local, base, draft, address, now)
        };
        if result.is_ok() {
            self.filter = Filter::default();
        }
        self.finish(result);
    }
    fn tick(&mut self, ctx: &egui::Context) -> Result<(), StoreError> {
        if self.panel.portals.tick(ctx, &mut self.repo)? {
            self.refresh();
        }
        if self.panel.tick(ctx, &mut self.repo)? {
            self.refresh()
        }
        if self.next <= Instant::now() {
            self.next = Instant::now() + Duration::from_secs(20);
            self.notify = self.repo.notifications()?;
            if self.notify {
                let result = app::deliver(&mut self.repo, Utc::now(), |title, s| {
                    self.notifier.send(title, s)
                })?;
                if result == Some(false) {
                    self.error = "系统未接受通知，请检查通知设置".into()
                }
                self.states = self.repo.delivery_states()?;
            }
        }
        ctx.request_repaint_after(self.next.saturating_duration_since(Instant::now()));
        Ok(())
    }
    fn draw(&mut self, ui: &mut Ui) {
        let now = Utc::now();
        if !self.demo {
            match self.panel.portals.show(ui.ctx(), &mut self.repo) {
                Ok(true) => self.refresh(),
                Err(e) => self.error = e.to_string(),
                _ => (),
            }
            match self.panel.show(ui.ctx(), &mut self.repo) {
                Ok(true) => self.refresh(),
                Err(e) => self.error = e.to_string(),
                _ => (),
            }
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(20));
        self.study_window(ui.ctx());
        self.artwork.background(ui);
        let compact = ui.available_width() < 820.;
        if compact {
            if self.editor.is_some() || self.management.active() {
                self.mobile_page = MobilePage::Detail;
            }
            ui.add_enabled_ui(self.editor.is_none() && !self.management.active(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.mobile_page, MobilePage::Tasks, "任务");
                    ui.selectable_value(&mut self.mobile_page, MobilePage::Filters, "平台与筛选");
                    ui.selectable_value(&mut self.mobile_page, MobilePage::Detail, "任务详情");
                });
            });
        }
        if !compact || self.mobile_page == MobilePage::Filters {
            egui::Panel::left("sources")
                .exact_size(if compact {
                    (ui.available_width() - 14.).max(180.)
                } else {
                    218.
                })
                .resizable(false)
                .show_separator_line(false)
                .frame(view::panel_frame(13, true))
                .show(ui, |ui| {
                    let mut notify = self.notify;
                    if view::sidebar(
                        ui,
                        &mut self.filter,
                        &self.tasks,
                        self.demo,
                        &mut notify,
                        &mut self.panel,
                        &self.artwork.icon,
                    ) {
                        self.error.clear();
                        self.panel.portals.reload(&self.repo);
                        if let Err(e) = self.panel.reload(&self.repo) {
                            self.error = e.to_string();
                        }
                        self.refresh();
                    }
                    if notify != self.notify {
                        match self.repo.set_notifications(notify) {
                            Ok(()) => {
                                self.notify = notify;
                                self.next = Instant::now();
                                ui.ctx().request_repaint();
                                if !notify {
                                    self.notifier = Default::default();
                                }
                            }
                            Err(e) => self.error = e.to_string(),
                        }
                    }
                });
        }
        if self.demo
            && let Some(scenario) = self.panel.simulation.take()
        {
            match demo::sync(&mut self.repo, &scenario).and_then(|()| self.panel.reload(&self.repo))
            {
                Ok(()) => {
                    self.error.clear();
                    self.panel.status = self.panel.inbox.summary().unwrap_or_default();
                    self.refresh();
                    if !self.panel.inbox_open && self.editor.is_none() && !self.management.active()
                    {
                        self.filter = Filter::default();
                        self.reveal_selection = true;
                        self.selected = self
                            .tasks
                            .iter()
                            .find(|t| t.source == Source::Pta && t.active())
                            .map(|t| t.id.clone())
                            .unwrap_or_default();
                    }
                }
                Err(e) => self.error = e.to_string(),
            }
        }
        if self.panel.inbox_open {
            self.management.reset();
            self.draw_inbox(ui);
            return;
        }
        let matches = self.filter.apply(&self.tasks, now, &Local);
        let index = matches.iter().position(|t| t.id == self.selected);
        if index.is_none() {
            self.selected = matches.first().map_or_else(String::new, |t| t.id.clone());
            self.reveal_selection = true;
        }
        let selected = matches.get(index.unwrap_or_default()).copied();
        if std::mem::take(&mut self.study_preview_pending)
            && let Some(t) = selected
        {
            self.study.select(&mut self.repo, t);
            ui.ctx().request_repaint();
        }
        self.management.validate(&matches, selected);
        let mut command = None;
        let mut action = None;
        let mut add = false;
        let mut save = false;
        let mut cancel = false;
        if !compact || self.mobile_page == MobilePage::Detail {
            egui::Panel::right("detail")
                .exact_size(if compact {
                    (ui.available_width() - 14.).max(180.)
                } else {
                    310.
                })
                .resizable(false)
                .show_separator_line(false)
                .frame(view::panel_frame(18, false))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt((
                            "right",
                            self.editor.is_some(),
                            self.edit_conflict,
                            self.management.active(),
                            &self.selected,
                        ))
                        .show(ui, |ui| {
                            if !self.error.is_empty() {
                                ui.colored_label(RED, &self.error);
                            }
                            if let Some(edit) = self.editor.as_mut() {
                                if self.edit_conflict {
                                    command = management::conflict_choices(ui);
                                }
                                (save, cancel) = edit.draw(ui);
                            } else if self.management.active() {
                                command = self.management.panel(ui, &matches, selected);
                            } else if let Some(t) = selected {
                                action = view::detail(
                                    ui,
                                    t,
                                    now,
                                    self.notify,
                                    self.links.contains(&t.id),
                                    self.demo,
                                    &self.states,
                                );
                                self.study.detail(ui, &self.repo, t);
                                timeline::show(ui, &self.repo, t);
                                self.management.delete_button(ui, t);
                            } else {
                                view::empty_detail(
                                    ui,
                                    &self.artwork,
                                    self.tasks.is_empty(),
                                    &mut self.panel,
                                );
                            }
                        });
                });
        }
        if !compact || self.mobile_page == MobilePage::Tasks {
            egui::CentralPanel::default()
                .frame(view::center_frame())
                .show(ui, |ui| {
                    let can_add = self.editor.is_none() && !self.management.active();
                    add = view::header(ui, &self.artwork, &matches, now, can_add);
                    view::toolbar(ui, &mut self.filter, &self.tasks);
                    inbox::headline(ui, &mut self.panel, self.demo);
                    let request = self
                        .management
                        .bar(ui, &matches, self.editor.is_some(), |ui| {
                            presets::show(ui, &mut self.repo, &mut self.filter);
                            if !self.demo {
                                quiet::show(ui, &mut self.repo);
                            }
                        });
                    if let Some(request) = request {
                        command = Some(request);
                    }
                    let mut list = egui::ScrollArea::vertical()
                        .id_salt("task_list")
                        .auto_shrink([false, false]);
                    if matches.is_empty() {
                        list.vertical_scroll_offset(0.).show(ui, |ui| {
                            match view::empty_list(
                                ui,
                                &self.artwork,
                                self.tasks.is_empty(),
                                &self.panel.inbox,
                            ) {
                                Some(view::EmptyAction::Reset) => self.filter = Filter::default(),
                                Some(view::EmptyAction::Inbox) => self.panel.inbox_open = true,
                                None => (),
                            }
                        });
                        return;
                    }
                    if std::mem::take(&mut self.reveal_selection) {
                        let stride = view::ROW_HEIGHT + ui.spacing().item_spacing.y;
                        let top = index.unwrap_or_default().saturating_sub(1) as f32 * stride;
                        list = list.vertical_scroll_offset(top);
                    }
                    list.show_rows(ui, view::ROW_HEIGHT, matches.len(), |ui, range| {
                        for task in &matches[range] {
                            if self.management.row(ui, task, self.selected == task.id, now)
                                && self.editor.is_none()
                            {
                                self.selected = task.id.clone();
                                if compact {
                                    self.mobile_page = MobilePage::Detail;
                                }
                            }
                        }
                    });
                });
        }
        if let Some(request) = command {
            self.run_management(request, now);
            return;
        }
        if add && self.editor.is_none() && !self.management.active() {
            self.error.clear();
            self.management.reset();
            self.editor = Some(Editor::new(None, &self.filter.platform));
            if compact {
                self.mobile_page = MobilePage::Detail;
            }
            return;
        }
        if let (Some(t), Some(a)) = (selected, action) {
            self.error.clear();
            self.management.reset();
            match a {
                view::Action::Edit => match Self::editor_for(&self.repo, t) {
                    Ok(edit) => self.editor = Some(edit),
                    Err(e) => {
                        self.error = e.to_string();
                        self.refresh();
                    }
                },
                view::Action::Study => {
                    if let Err(e) = self.study.show_for(&mut self.repo, t) {
                        self.error = e.into();
                    }
                }
                view::Action::QuickStudy => {
                    if let Err(e) = self.study.quick(&mut self.repo, t, self.demo) {
                        self.error = e.into();
                    }
                }
                view::Action::Open => match app::read_link(&self.repo, &system::Local, t) {
                    Ok(Some(v)) => {
                        if webbrowser::open(&v).is_err() {
                            self.error = "无法打开系统默认浏览器".into()
                        }
                    }
                    Err(e) => self.error = e.to_string(),
                    _ => self.error = "请刷新任务链接".into(),
                },
                view::Action::Change(change) => {
                    let result = self.repo.change(&t.id, t.revision, change, now);
                    self.finish(result);
                }
            }
        }
        if save {
            self.save();
        }
        if cancel {
            self.editor = None;
            self.edit_conflict = false;
            self.error.clear();
        }
    }
}
impl eframe::App for Dashboard {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if !self.demo
            && let Err(e) = self.tick(ctx)
        {
            self.error = e.to_string();
        }
        self.poll_study(ctx);
    }
    fn on_exit(&mut self) {
        self.finish_study();
    }
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}
fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(Color32::WHITE))
        .corner_radius(18)
        .fill(Color32::from_rgb(92, 105, 212))
        .min_size(egui::vec2(108., 35.))
}
fn caption(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).size(13.).color(MUTED));
}
fn populate(repo: &mut Repository) -> Result<(), StoreError> {
    let now = Utc::now();
    for (platform, title, course, hours, notes, done) in [
        (
            "pta",
            "完成第六周编程练习",
            "数据结构",
            Some(1),
            "先复习栈和队列，再整理边界条件。",
            false,
        ),
        (
            "chaoxing",
            "提交光栅衍射实验报告",
            "大学物理实验",
            Some(9),
            "附上原始数据和误差分析。",
            false,
        ),
        ("mooc", "复习线性方程组", "线性代数", Some(36), "", false),
        (
            "yuketang",
            "阅读案例并整理讨论提纲",
            "管理学",
            Some(62),
            "",
            false,
        ),
        ("pta", "整理上周错题", "程序设计", None, "", false),
        ("chaoxing", "完成听力练习", "大学英语", Some(-3), "", true),
    ] {
        let t = repo.create(
            Draft {
                title: title.into(),
                platform_id: platform.into(),
                course_name: course.into(),
                notes: notes.into(),
                deadline_kind: if hours.is_some() {
                    DeadlineKind::Known
                } else {
                    DeadlineKind::None
                },
                deadline_utc: hours.map(|h| now + TimeDelta::hours(h)),
                ..Default::default()
            },
            now,
        )?;
        if done {
            repo.change(&t.id, 1, Change::SetState(State::Completed), now)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod mobile_tests;
#[cfg(test)]
mod tests;
