use super::*;
use egui::{Align, Frame, Layout, Stroke, vec2};
use study_task_app::pta;
use study_task_store::{CourseStatus, Selection, SyncInbox};

mod diagnostics;
#[cfg(test)]
mod tests;

fn badge(ui: &mut Ui, text: &str, color: Color32) {
    let fill = match color {
        GREEN => Color32::from_rgb(229, 246, 239),
        RED => Color32::from_rgb(255, 237, 236),
        AMBER => Color32::from_rgb(255, 244, 219),
        _ => PAPER,
    };
    Frame::NONE
        .fill(fill)
        .corner_radius(13)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(13.).color(color))
        });
}

pub fn pending(inbox: &SyncInbox) -> usize {
    if inbox.latest.is_none() {
        return 0;
    }
    inbox
        .selection
        .keys
        .len()
        .saturating_sub(inbox.count(CourseStatus::Complete))
}

fn overview(inbox: &SyncInbox) -> (String, Color32) {
    let total = inbox.selection.keys.len();
    let Some(run) = &inbox.latest else {
        return (
            if total == 0 {
                "尚未选课".into()
            } else {
                format!("已选 {total} 门，尚未同步")
            },
            MUTED,
        );
    };
    if run.read == 0
        && let Some(issue) = &run.issue
    {
        return (issue.clone(), RED);
    }
    let complete = inbox.count(CourseStatus::Complete);
    let failed = inbox.count(CourseStatus::Failed);
    let review = inbox.count(CourseStatus::Review);
    let mut text = format!("完整 {complete}/{total} 门");
    let mut color = GREEN;
    if review > 0 {
        text.push_str(&format!("  ·  {review} 待核对"));
        color = AMBER;
    }
    if failed > 0 {
        text.push_str(&format!("  ·  {failed} 读取失败"));
        color = RED;
    }
    (text, color)
}

pub fn headline(ui: &mut Ui, panel: &mut panel::Panel, demo: bool) {
    let (summary, color) = overview(&panel.inbox);
    let note = if panel.busy() {
        panel.status.clone()
    } else if demo {
        "离线模拟".into()
    } else {
        panel.schedule()
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = 18.;
        let (r, _) = ui.allocate_exact_size(vec2(8., 8.), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 3.5, color);
        if ui
            .link(
                RichText::new(format!("PTA  ·  {summary}"))
                    .size(13.)
                    .color(INK),
            )
            .clicked()
        {
            panel.inbox_open = true;
        }
        caption(ui, &note);
    });
}

enum Action {
    Back,
    Setup,
    Full,
    SimulateMissing,
    Retry(Option<String>),
    Task(String),
    Course(String),
}

#[derive(Default)]
struct TaskGroups<'a> {
    review: Vec<&'a Task>,
    history: Vec<&'a Task>,
}

fn task_groups<'a>(tasks: &'a [Task], selection: &Selection) -> TaskGroups<'a> {
    let mut groups = TaskGroups::default();
    for task in tasks {
        if task.source != Source::Pta || !selection.keys.contains(&task.recording_course_key) {
            continue;
        }
        if task.missing_from_platform() {
            groups.history.push(task);
        } else if task.attention() || task.needs_verification() {
            groups.review.push(task);
        }
    }
    groups
}

fn course_health_note(inbox: &SyncInbox, key: &str) -> Option<String> {
    let health = inbox.health.get(key)?;
    let mut parts = Vec::new();
    let failures = health.consecutive_failures;
    if failures > 0 {
        parts.push(format!("连续失败 {failures} 次"));
    }
    // The current result already shows its local time to the minute.
    if let Some(last) = health.last_complete
        && inbox.courses.get(key).is_none_or(|current| {
            last.timestamp().div_euclid(60) != current.finished.timestamp().div_euclid(60)
        })
    {
        let at = last.with_timezone(&Local).format("%m-%d %H:%M");
        parts.push(format!("上次完整 {at}"));
    }
    (!parts.is_empty()).then(|| parts.join("  ·  "))
}

impl Dashboard {
    pub(super) fn draw_inbox(&mut self, ui: &mut Ui) {
        let mut action = None;
        egui::Panel::right("inbox_attention")
            .exact_size(310.)
            .resizable(false)
            .show_separator_line(false)
            .frame(view::panel_frame(18, false))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("inbox_right")
                    .show(ui, |ui| {
                        self.review_tasks(ui, &mut action);
                    });
            });
        egui::CentralPanel::default()
            .frame(view::center_frame())
            .show(ui, |ui| {
                let (area, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 108.), egui::Sense::hover());
                self.artwork.banner(ui, area, true);
                let start = area.min + vec2(22., 14.);
                ui.painter().text(
                    start,
                    egui::Align2::LEFT_TOP,
                    "同步收件箱",
                    egui::FontId::proportional(25.),
                    INK,
                );
                if ui
                    .place(
                        egui::Rect::from_min_size(start + vec2(0., 44.), vec2(104., 34.)),
                        primary("返回清单"),
                    )
                    .clicked()
                {
                    action = Some(Action::Back);
                }
                if !self.error.is_empty() {
                    ui.colored_label(RED, &self.error);
                }
                egui::ScrollArea::vertical()
                    .id_salt("inbox_courses")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if !self.demo {
                            self.panel.portals.inbox(ui, &self.repo);
                        }
                        self.sync_card(ui, &mut action);
                        self.course_cards(ui, &mut action);
                    });
            });
        let Some(action) = action else { return };
        match action {
            Action::Back => self.panel.inbox_open = false,
            Action::Setup => self.panel.open = true,
            Action::Task(id) => {
                self.selected = id;
                self.reveal_selection = true;
                self.filter = Filter::default();
                self.panel.inbox_open = false;
            }
            Action::Course(key) => {
                self.reveal_selection = true;
                self.filter = Filter {
                    platform: "pta".into(),
                    course_key: key,
                    ..Default::default()
                };
                self.panel.inbox_open = false;
            }
            Action::SimulateMissing => {
                self.panel.simulation = Some(demo::Scenario::Missing {
                    keep_failure: self.panel.inbox.count(CourseStatus::Failed) > 0,
                });
            }
            Action::Full | Action::Retry(_) => {
                let plan = if let Action::Retry(key) = action {
                    let Some(plan) = self.panel.inbox.retry(key.as_deref()) else {
                        return;
                    };
                    Some(plan)
                } else {
                    None
                };
                self.error.clear();
                if self.demo {
                    self.panel.simulation =
                        Some(plan.map_or(demo::Scenario::Full, demo::Scenario::Retry));
                } else if let Err(e) = self.panel.sync(ui.ctx(), &self.repo, plan) {
                    self.error = e.to_string();
                }
            }
        }
        ui.ctx().request_repaint();
    }

    fn sync_card(&self, ui: &mut Ui, action: &mut Option<Action>) {
        let inbox = &self.panel.inbox;
        card().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("PTA").size(20.).strong());
                if inbox.latest.is_some() {
                    caption(ui, &format!("已选 {} 门课程", inbox.selection.keys.len()));
                } else {
                    caption(ui, &overview(inbox).0);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    diagnostics::show(ui, inbox, self.demo, self.panel.busy());
                    caption(
                        ui,
                        &if self.demo {
                            "离线模拟".into()
                        } else {
                            self.panel.schedule()
                        },
                    );
                });
            });
            if let Some(run) = &inbox.latest {
                let total = inbox.selection.keys.len();
                ui.horizontal_wrapped(|ui| {
                    for (status, label, color) in [
                        (CourseStatus::Complete, "已读全", GREEN),
                        (CourseStatus::Review, "待核对", AMBER),
                        (CourseStatus::Failed, "读取失败", RED),
                    ] {
                        let count = inbox.count(status);
                        if count > 0 {
                            badge(ui, &format!("{label}  {count} 门"), color);
                        }
                    }
                    let missing = total.saturating_sub(inbox.courses.len());
                    if missing > 0 {
                        badge(ui, &format!("无读取结果  {missing} 门"), MUTED);
                    }
                });
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 6.), egui::Sense::hover());
                ui.painter().rect_filled(r, 3, LINE);
                let mut left = r.left();
                for (status, fill) in [
                    (CourseStatus::Complete, Color32::from_rgb(81, 187, 165)),
                    (CourseStatus::Review, Color32::from_rgb(238, 174, 62)),
                    (CourseStatus::Failed, Color32::from_rgb(238, 136, 129)),
                ] {
                    let count = inbox.count(status);
                    if count == 0 {
                        continue;
                    }
                    let width = r.width() * count as f32 / total as f32;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(left, r.top()),
                            vec2((width - 2.).max(1.), 6.),
                        ),
                        3,
                        fill,
                    );
                    left += width;
                }
                let op = if run.retry { "重试" } else { "同步" };
                let at = run.finished.with_timezone(&Local).format("%m-%d %H:%M");
                caption(
                    ui,
                    &format!(
                        "{at}   {op} {} 门   ·   {} 次请求   ·   保存 {} 项",
                        run.targeted, run.requests, run.saved
                    ),
                );
                if run.read == 0
                    && let Some(issue) = run.issue.as_deref()
                {
                    let stage = run.failed_stage.as_deref().unwrap_or("同步");
                    ui.colored_label(
                        RED,
                        format!("{stage}失败（{issue}），已保留原任务。{}", advice(issue)),
                    );
                }
            } else {
                caption(
                    ui,
                    if self.demo {
                        "试试左侧的“模拟部分失败”，再单独重试未读全的课程。"
                    } else {
                        "在官方窗口登录并保存选课后，这里会显示每门课的读取结果。"
                    },
                );
            }
            ui.add_space(3.);
            ui.horizontal_wrapped(|ui| {
                if self.panel.busy() {
                    ui.spinner();
                    ui.label(&self.panel.status);
                    if ui.button("查看进度").clicked() {
                        *action = Some(Action::Setup);
                    }
                    return;
                }
                if inbox.count(CourseStatus::Failed) > 0
                    && ui
                        .add_enabled(self.panel.ready(), primary("重试失败课程"))
                        .clicked()
                {
                    *action = Some(Action::Retry(None));
                }
                if self.demo || !inbox.selection.keys.is_empty() {
                    let label = if self.demo {
                        "模拟全部同步"
                    } else {
                        "同步全部"
                    };
                    if ui
                        .add_enabled(self.demo || self.panel.ready(), egui::Button::new(label))
                        .clicked()
                    {
                        *action = Some(Action::Full);
                    }
                }
                if self.demo
                    && demo::can_simulate_missing(&self.tasks, &inbox.selection)
                    && ui
                        .button("模拟任务消失")
                        .on_hover_text("让“图的遍历与最短路径”暂时不出现在算法设计的列表中。")
                        .clicked()
                {
                    *action = Some(Action::SimulateMissing);
                }
                if !self.demo && ui.button("登录与选课").clicked() {
                    *action = Some(Action::Setup);
                }
            });
            if !self.panel.busy() && !inbox.selection.keys.is_empty() && !self.panel.ready() {
                caption(ui, "请先在登录与选课中核对并保存课程。");
            }
        });
    }

    fn course_cards(&self, ui: &mut Ui, action: &mut Option<Action>) {
        let inbox = &self.panel.inbox;
        if inbox.selection.keys.is_empty() {
            return;
        }
        ui.add_space(9.);
        ui.label(RichText::new("课程读取情况").strong().size(16.));
        let mut classes: Vec<_> = inbox.selection.keys.iter().enumerate().collect();
        classes.sort_by_key(|(_, key)| match inbox.courses.get(*key).map(|c| c.status) {
            Some(CourseStatus::Failed) => 0,
            Some(CourseStatus::Review) => 1,
            None => 2,
            Some(CourseStatus::Complete) => 3,
        });
        for (idx, key) in classes {
            let result = inbox.courses.get(key);
            let name = self
                .panel
                .course_name(key)
                .cloned()
                .or_else(|| {
                    self.tasks
                        .iter()
                        .find(|t| t.recording_course_key == *key)
                        .map(|t| t.course_name.clone())
                })
                .unwrap_or_else(|| format!("已选课程 {}", idx + 1));
            let (label, color) = match result.map(|c| c.status) {
                Some(CourseStatus::Failed) => ("读取失败", RED),
                Some(CourseStatus::Review) => ("待核对", AMBER),
                Some(CourseStatus::Complete) => ("已读全", GREEN),
                None => ("未读到结果", MUTED),
            };
            ui.push_id(key, |ui| {
                card().show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        badge(ui, label, color);
                        let right = 90.;
                        ui.allocate_ui(vec2((ui.available_width() - right).max(60.), 30.), |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&name).strong().size(16.))
                                    .truncate(),
                            )
                            .on_hover_text(&name);
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if result.is_some_and(|c| c.status == CourseStatus::Failed) {
                                if ui
                                    .add_enabled(self.panel.ready(), egui::Button::new("重试本课"))
                                    .clicked()
                                {
                                    *action = Some(Action::Retry(Some(key.clone())));
                                }
                            } else if self.tasks.iter().any(|t| t.recording_course_key == *key)
                                && ui
                                    .add_enabled(
                                        self.editor.is_none(),
                                        egui::Button::new("查看任务"),
                                    )
                                    .clicked()
                            {
                                *action = Some(Action::Course(key.clone()));
                            }
                        });
                    });
                    if let Some(c) = result {
                        let at = c.finished.with_timezone(&Local).format("%m-%d %H:%M");
                        if c.status == CourseStatus::Failed && c.observed == 0 {
                            caption(ui, &format!("{at}   ·   未取得完整列表，已有任务保留"));
                        } else {
                            caption(
                                ui,
                                &format!(
                                    "{at}   ·   发现 {} 项   ·   保存 {} 项",
                                    c.observed, c.saved
                                ),
                            );
                        }
                        if let Some(issue) = c.issue.as_deref() {
                            ui.colored_label(color, format!("{issue}。{}", advice(issue)));
                        }
                    }
                    if let Some(note) = course_health_note(inbox, key) {
                        caption(ui, &note);
                    }
                })
            });
        }
    }

    fn inbox_task_link(&self, ui: &mut Ui, task: &Task, course: &str, action: &mut Option<Action>) {
        ui.push_id(&task.id, |ui| {
            ui.add_space(4.);
            caption(ui, course);
            let label = RichText::new(&task.title).color(BLUE).size(15.);
            if ui
                .add_enabled(
                    self.editor.is_none(),
                    egui::Button::new(label).wrap().fill(PALE),
                )
                .clicked()
            {
                *action = Some(Action::Task(task.id.clone()));
            }
        });
    }

    fn review_tasks(&self, ui: &mut Ui, action: &mut Option<Action>) {
        let TaskGroups { review, history } = task_groups(&self.tasks, &self.panel.inbox.selection);
        ui.add_space(5.);
        ui.label(
            RichText::new(format!("待核对任务  ·  {}", review.len()))
                .size(18.)
                .strong(),
        );
        if review.is_empty() {
            caption(ui, "已保存的选课任务中暂无待核对项。");
        } else {
            caption(ui, "打开任务查看官网状态和时间依据。");
        }
        for task in review {
            self.inbox_task_link(ui, task, &task.course_name, action);
            ui.colored_label(
                AMBER,
                if task.attention() {
                    "官网要求有变化"
                } else {
                    "状态或时间待核对"
                },
            );
        }
        if self.editor.is_some() {
            caption(ui, "请先返回清单完成当前编辑。");
        }
        ui.add_space(12.);
        ui.separator();
        ui.label(
            RichText::new(format!("历史记录  ·  {}", history.len()))
                .size(17.)
                .strong(),
        );
        if !history.is_empty() {
            caption(
                ui,
                "以下任务在该课程最近一次完整列表中未出现。已保留原记录，暂停提醒。",
            );
            if self.demo {
                caption(ui, "点击“模拟全部同步”可恢复演示任务。");
            }
        }
        for task in history {
            let course = self
                .panel
                .course_name(&task.recording_course_key)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(&task.course_name);
            self.inbox_task_link(ui, task, course, action);
        }
        ui.add_space(12.);
        ui.separator();
        ui.label(RichText::new("手动记录").size(17.).strong());
        caption(ui, "手动任务不计入课程覆盖率。");
        for &(id, label) in PLATFORMS {
            let count = self
                .tasks
                .iter()
                .filter(|t| t.platform_id == id && t.source == Source::Manual)
                .count();
            if count > 0 {
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        caption(ui, &format!("{count} 项"))
                    });
                });
            }
        }
    }
}

fn card() -> Frame {
    Frame::NONE
        .fill(Color32::WHITE)
        .corner_radius(14)
        .inner_margin(16)
        .stroke(Stroke::new(1., LINE))
}

fn advice(issue: &str) -> &'static str {
    match issue {
        pta::LOGIN => "请重新登录 PTA。",
        pta::NETWORK => "网络恢复后可以重试。",
        pta::LIMIT => "请稍后再试。",
        pta::DENIED => "请在官网确认课程权限。",
        study_task_store::REVIEW => "请到官网确认。",
        "已选课程与当前账号目录不符" | "账号或题目集归属变化" => {
            "请核对账号并重新选课。"
        }
        _ => "请核对官网信息，已有任务会保留。",
    }
}
