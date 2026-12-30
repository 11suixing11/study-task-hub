use super::*;
use browser::Job;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use study_task_app::pta::{self, Report};
use study_task_store::{RetryPlan, Selection, SyncBatch, SyncInbox};

#[cfg(test)]
mod picker_tests;

fn matching_courses<'a>(
    catalog: &'a BTreeMap<String, String>,
    search: &str,
) -> Vec<(&'a str, &'a str)> {
    let query = search.trim().to_lowercase();
    catalog
        .iter()
        .filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query))
        .map(|(key, name)| (key.as_str(), name.as_str()))
        .collect()
}

fn set_checked(checks: &mut BTreeSet<String>, key: &str, checked: bool) {
    if checked {
        checks.insert(key.to_owned());
    } else {
        checks.remove(key);
    }
}

struct Work {
    job: Job,
    sel: Selection,
    retry: Option<RetryPlan>,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Report, &'static str>>,
    start: chrono::DateTime<Utc>,
}
impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed)
    }
}
pub struct Panel {
    pub(crate) portals: portals::Manager,
    profile: PathBuf,
    work: Option<Work>,
    pub inbox: SyncInbox,
    pub inbox_open: bool,
    pub simulation: Option<demo::Scenario>,
    checks: BTreeSet<String>,
    catalog: Option<BTreeMap<String, String>>,
    course_search: String,
    picker_epoch: u64,
    pub open: bool,
    pub status: String,
    next: Instant,
    refresh_at: Instant,
    confirm: bool,
}
impl Panel {
    pub fn new(path: &Path, repo: &Repository) -> Result<Self, StoreError> {
        let inbox = repo.pta_inbox()?;
        Ok(Self {
            portals: portals::Manager::new(path, repo)?,
            profile: path.with_file_name("webview-profile-pta"),
            checks: inbox.selection.keys.clone(),
            status: inbox.summary().unwrap_or_else(|| "尚未同步".into()),
            inbox,
            inbox_open: false,
            simulation: None,
            catalog: None,
            course_search: String::new(),
            picker_epoch: 0,
            work: None,
            open: false,
            confirm: false,
            refresh_at: Instant::now(),
            next: Instant::now() + Duration::from_secs(10),
        })
    }
    pub fn reload(&mut self, repo: &Repository) -> Result<(), StoreError> {
        let inbox = repo.pta_inbox()?;
        let changed = inbox.selection.keys != self.inbox.selection.keys;
        self.inbox = inbox;
        if changed {
            self.restore_checks();
            self.status = self.inbox.summary().unwrap_or_else(|| "尚未同步".into());
        }
        Ok(())
    }
    fn restore_checks(&mut self) {
        self.checks.clone_from(&self.inbox.selection.keys);
        if let Some(catalog) = &self.catalog {
            self.checks.retain(|key| catalog.contains_key(key));
        }
    }
    fn replace_catalog(&mut self, catalog: Option<BTreeMap<String, String>>) {
        self.catalog = catalog;
        self.restore_checks();
        self.course_search.clear();
        // A fresh widget id also isolates egui's undo history across accounts.
        self.picker_epoch = self.picker_epoch.wrapping_add(1);
    }
    pub fn busy(&self) -> bool {
        self.work.is_some()
    }
    pub fn ready(&self) -> bool {
        !self.busy() && !self.checks.is_empty() && self.checks == self.inbox.selection.keys
    }
    pub fn course_name(&self, key: &str) -> Option<&String> {
        self.catalog
            .as_ref()
            .and_then(|catalog| catalog.get(key))
            .or_else(|| self.inbox.names.get(key))
    }
    pub fn schedule(&self) -> String {
        if !self.inbox.selection.automatic {
            return "自动同步未开启".into();
        }
        if self
            .work
            .as_ref()
            .is_some_and(|w| w.job == Job::Sync && w.retry.is_none())
        {
            return "正在同步全部课程".into();
        }
        let wait = self.next.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return "即将自动同步".into();
        }
        let time = Local::now() + wait;
        format!("下次同步 {}", time.format("%H:%M"))
    }
    pub fn sync(
        &mut self,
        ctx: &egui::Context,
        repo: &Repository,
        retry: Option<RetryPlan>,
    ) -> Result<(), StoreError> {
        if !self.ready() || !repo.pta_request_current(&self.inbox.selection, retry.as_ref())? {
            self.reload(repo)?;
            self.status = self.inbox.summary().unwrap_or_else(|| "尚未同步".into());
            return Err(StoreError::Conflict);
        }
        self.start(ctx, Job::Sync, retry);
        Ok(())
    }
    fn start(&mut self, ctx: &egui::Context, job: Job, retry: Option<RetryPlan>) {
        if self.work.is_some() {
            return;
        }
        if job == Job::Login {
            self.replace_catalog(None);
        }
        let profile = self.profile.clone();
        let sel = self.inbox.selection.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        self.work = Some(Work {
            job,
            sel: sel.clone(),
            retry: retry.clone(),
            stop: stop.clone(),
            rx,
            start: Utc::now(),
        });
        self.status = match job {
            Job::Login => "登录后请关闭官方窗口",
            Job::Clear => "正在清除登录",
            Job::Catalog => "正在读取课程",
            Job::Sync if retry.is_some() => "正在重试失败课程",
            Job::Sync => "正在同步题目集",
        }
        .into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = browser::run(&profile, job, &sel, retry.as_ref(), &stop);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    fn apply(
        &mut self,
        repo: &mut Repository,
        work: &Work,
        report: Report,
    ) -> Result<(), StoreError> {
        if work.job == Job::Clear {
            self.replace_catalog(None);
            self.checks.clear();
            let mut s = self.inbox.selection.clone();
            s.keys.clear();
            s.automatic = false;
            repo.select_pta(&s, Utc::now())?;
            self.reload(repo)?;
            self.status = if cfg!(target_os = "android") {
                "登录已隔离，旧缓存将在重启时清除，任务保留"
            } else {
                "已清除预览版登录，原任务已保留"
            }
            .into();
            return Ok(());
        }
        let batch = report.batch;
        if batch.issue == Some(pta::LOGIN) {
            self.replace_catalog(None);
        } else if let Some(classes) = report.catalog {
            self.status = format!("已读取 {} 门课，请勾选后保存", classes.len());
            if work.job != Job::Sync || self.catalog.as_ref() != Some(&classes) {
                self.replace_catalog(Some(classes));
            }
        }
        if work.job == Job::Sync {
            repo.record_pta(&work.sel, &batch, work.start, Utc::now())?;
            self.reload(repo)?;
            self.status = self.inbox.summary().unwrap_or_default();
        }
        if let Some(e) = batch.issue {
            if work.job != Job::Sync {
                self.status = format!("{e}，保留原记录")
            }
            if e == pta::LOGIN && self.inbox.selection.automatic {
                let mut sel = self.inbox.selection.clone();
                sel.automatic = false;
                repo.select_pta(&sel, Utc::now())?;
                self.reload(repo)?;
            }
        }
        Ok(())
    }
    pub fn tick(&mut self, ctx: &egui::Context, repo: &mut Repository) -> Result<bool, StoreError> {
        if let Some(w) = &self.work {
            ctx.request_repaint_after(Duration::from_millis(300));
            let result = match w.rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(_) => Err("读取线程中断"),
            };
            let w = self.work.take().unwrap();
            if w.job == Job::Sync && w.retry.is_none() {
                self.next = Instant::now() + Duration::from_secs(1800);
            }
            if w.stop.load(Ordering::Relaxed) {
                self.status = "已取消，原记录保留".into();
                return Ok(false);
            }
            let report = match result {
                Ok(r) => r,
                Err(e) if w.job == Job::Sync => Report {
                    batch: SyncBatch {
                        issue: Some(e),
                        failed_stage: Some("读取窗口"),
                        retry: w.retry.clone(),
                        ..Default::default()
                    },
                    catalog: None,
                },
                Err(e) => {
                    self.status = e.into();
                    return Ok(false);
                }
            };
            if let Err(e) = self.apply(repo, &w, report) {
                self.status = e.to_string();
                self.reload(repo)?;
                return Err(e);
            }
            return Ok(true);
        }
        // Ordinary manual PTA edits may also advance the shared course revision.
        if Instant::now() >= self.refresh_at {
            self.refresh_at = Instant::now() + Duration::from_secs(5);
            let current = repo.selection()?;
            if current != self.inbox.selection {
                self.reload(repo)?;
            }
        }
        if self.inbox.selection.automatic && !self.inbox.selection.keys.is_empty() {
            if self.next <= Instant::now() {
                self.reload(repo)?;
                if self.inbox.selection.automatic {
                    self.start(ctx, Job::Sync, None)
                }
            } else {
                ctx.request_repaint_after(self.next.saturating_duration_since(Instant::now()))
            }
        }
        Ok(false)
    }
    fn course_picker(&mut self, ui: &mut Ui) {
        let Some(catalog) = &self.catalog else {
            caption(ui, "登录或刷新后可更改选课。未选课程的已有任务仍保留。");
            return;
        };
        let mut list = egui::ScrollArea::vertical()
            .id_salt(("pta_courses", self.picker_epoch))
            .max_height(165.)
            .auto_shrink([false, false]);
        let reset_scroll = ui
            .horizontal(|ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.course_search)
                        .id_salt(("pta_course_search", self.picker_epoch))
                        .hint_text("搜索课程名称")
                        .desired_width(340.),
                );
                if ui
                    .add_enabled(
                        !self.course_search.is_empty(),
                        egui::Button::new("清空搜索"),
                    )
                    .clicked()
                {
                    self.course_search.clear();
                    return true;
                }
                search.changed()
            })
            .inner;
        if reset_scroll {
            list = list.vertical_scroll_offset(0.);
        }
        let matches = matching_courses(catalog, &self.course_search);
        ui.horizontal_wrapped(|ui| {
            let selected = matches
                .iter()
                .filter(|(key, _)| self.checks.contains(*key))
                .count();
            let select_all = ui
                .add_enabled(selected < matches.len(), egui::Button::new("全选匹配项"))
                .clicked();
            let deselect_all = ui
                .add_enabled(selected > 0, egui::Button::new("取消勾选匹配项"))
                .clicked();
            if select_all || deselect_all {
                for &(key, _) in &matches {
                    set_checked(&mut self.checks, key, select_all);
                }
            }
            caption(
                ui,
                &format!(
                    "已选 {} 门 · 匹配 {}/{} 门",
                    self.checks.len(),
                    matches.len(),
                    catalog.len()
                ),
            );
        });
        list.show(ui, |ui| {
            if catalog.is_empty() {
                caption(ui, "当前目录没有课程。");
            } else if matches.is_empty() {
                caption(ui, "没有匹配的课程，请修改搜索词。");
            }
            for (key, name) in matches {
                ui.push_id(key, |ui| {
                    let mut checked = self.checks.contains(key);
                    if ui.checkbox(&mut checked, name).changed() {
                        set_checked(&mut self.checks, key, checked);
                    }
                    if let Some(result) = self.inbox.courses.get(key) {
                        caption(ui, &result.summary());
                    }
                });
            }
        });
    }

    fn save_settings(
        &mut self,
        repo: &mut Repository,
        save_courses: bool,
        automatic: bool,
    ) -> Result<(), StoreError> {
        let mut sel = self.inbox.selection.clone();
        if save_courses {
            sel.keys.clone_from(&self.checks);
        }
        sel.automatic = automatic;
        repo.select_pta(&sel, Utc::now())?;
        self.reload(repo)?;
        if automatic && !save_courses {
            self.next = Instant::now() + Duration::from_secs(1800);
        }
        self.status = format!("已保存 {} 门课程", self.inbox.selection.keys.len());
        Ok(())
    }

    pub fn show(&mut self, ctx: &egui::Context, repo: &mut Repository) -> Result<bool, StoreError> {
        if !self.open {
            return Ok(false);
        }
        let mut open = true;
        let mut job = None;
        let mut save = false;
        let mut auto = self.inbox.selection.automatic;
        egui::Window::new("PTA · 课程与同步")
            .open(&mut open)
            .default_width(450.)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 5.;
                ui.label("登录官网后请关闭独立窗口。同步仅读取课程、题目集和答卷状态，不会开始考试或提交。");
                ui.colored_label(BLUE, &self.status);
                if let Some(w) = &self.work {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        if w.job != Job::Clear && ui.button("取消操作").clicked() {
                            w.stop.store(true, Ordering::Relaxed);
                        }
                    });
                    return;
                }
                if self.confirm {
                    ui.label("清除预览版的登录和选课，停止同步并保留任务？");
                    ui.horizontal(|ui| {
                        if ui.button("确认清除").clicked() {
                            job = Some(Job::Clear);
                            self.confirm = false;
                        }
                        if ui.button("取消").clicked() {
                            self.confirm = false;
                        }
                    });
                    return;
                }
                ui.horizontal(|ui| {
                    if ui.button("官网登录").clicked() {
                        job = Some(Job::Login);
                    }
                    if ui.button("刷新课程").clicked() {
                        job = Some(Job::Catalog);
                    }
                    if ui.button("清除登录").clicked() {
                        self.confirm = true;
                    }
                });
                ui.separator();
                self.course_picker(ui);
                ui.label(format!("已保存 {} 门课程", self.inbox.selection.keys.len()));
                let ready = self.ready();
                ui.add_enabled(ready, egui::Checkbox::new(&mut auto, "运行期间每 30 分钟自动同步"));
                if self.inbox.selection.automatic {
                    caption(ui, &self.schedule());
                }
                ui.horizontal(|ui| {
                    save = ui.add_enabled(self.catalog.is_some(), primary("保存选课")).clicked();
                    if ui.add_enabled(ready, egui::Button::new("立即同步")).clicked() {
                        job = Some(Job::Sync);
                    }
                });
                caption(ui, "互评和特殊考试需到官网核对。公共练习库和 PAT 题库暂不采集。");
            });
        self.open = open;
        if save || auto != self.inbox.selection.automatic {
            self.save_settings(repo, save, auto)?;
            if save && !self.inbox.selection.keys.is_empty() {
                job = Some(Job::Sync)
            }
        }
        if let Some(job) = job {
            if job == Job::Sync {
                self.sync(ctx, repo, None)?;
            } else {
                self.start(ctx, job, None);
            }
        }
        Ok(save)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Repository, Panel) {
        #[cfg(target_os = "linux")]
        system::initialize(Path::new(":memory:")).unwrap();
        let mut repo = Repository::open(":memory:").unwrap();
        demo::sync(&mut repo, &demo::Scenario::Partial).unwrap();
        let mut sel = repo.selection().unwrap();
        sel.automatic = true;
        repo.select_pta(&sel, Utc::now()).unwrap();
        let panel = Panel::new(Path::new("fixture.db"), &repo).unwrap();
        (repo, panel)
    }

    fn receipt(panel: &mut Panel, result: Result<Report, &'static str>, cancelled: bool) {
        let (tx, rx) = mpsc::channel();
        panel.work = Some(Work {
            job: Job::Sync,
            sel: panel.inbox.selection.clone(),
            retry: Some(panel.inbox.retry(None).unwrap()),
            stop: Arc::new(AtomicBool::new(cancelled)),
            rx,
            start: Utc::now(),
        });
        assert!(tx.send(result).is_ok());
    }

    #[test]
    fn retry_cancellation_and_window_errors_do_not_postpone_full_read() {
        let (mut repo, mut panel) = setup();
        let ctx = egui::Context::default();
        let next = panel.next;
        let initial = panel.inbox.retry(None).unwrap();
        assert!(panel.schedule().starts_with("下次同步"));
        receipt(&mut panel, Ok(Report::default()), true);
        assert!(!panel.tick(&ctx, &mut repo).unwrap());
        assert_eq!(panel.next, next);
        assert!(
            repo.pta_request_current(&panel.inbox.selection, Some(&initial))
                .unwrap()
        );
        receipt(&mut panel, Err("无法启动独立 WebView2 窗口"), false);
        assert!(panel.tick(&ctx, &mut repo).unwrap());
        assert_eq!(panel.next, next);
        let run = panel.inbox.latest.as_ref().unwrap();
        assert!(run.retry && run.read == 0 && run.requests == 0);
        assert_eq!(run.failed_stage.as_deref(), Some("读取窗口"));
        assert!(panel.inbox.retry(None).is_some());
        assert!(matches!(
            panel.sync(&ctx, &repo, Some(initial)),
            Err(StoreError::Conflict)
        ));
        assert!(!panel.busy());
        assert_eq!(repo.list().unwrap().len(), 3);
    }

    #[test]
    fn login_failure_stops_schedule_and_keeps_selected_classes() {
        let (mut repo, mut panel) = setup();
        let report = pta::run_scoped(
            |_| Err(pta::LOGIN),
            Some(&panel.inbox.selection),
            panel.inbox.retry(None).as_ref(),
            &system::Local,
        );
        receipt(&mut panel, Ok(report), false);
        assert!(panel.tick(&egui::Context::default(), &mut repo).unwrap());
        let restored = repo.pta_inbox().unwrap();
        assert!(!restored.selection.automatic && restored.selection.keys.len() == 3);
        assert_eq!(panel.schedule(), "自动同步未开启");
        assert_eq!(restored.latest.unwrap().issue.as_deref(), Some(pta::LOGIN));
        assert_eq!(repo.list().unwrap().len(), 3);
        assert_eq!(restored.courses.len(), 3);
    }
}
