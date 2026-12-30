//! Selection and confirmation are scoped to the filtered task versions on screen.
use super::*;
use chrono::DateTime;
use std::collections::HashMap;
use study_task_store::{BulkAction, BulkUndo};

#[derive(Default)]
pub(super) struct Management {
    mode: Mode,
    undo: Option<BulkUndo>,
    notice: String,
}

#[derive(Default)]
enum Mode {
    #[default]
    Browse,
    Batch(Batch),
    Delete(String, i32),
}

pub(super) enum Command {
    Apply,
    Undo,
    Delete,
    KeepLocal,
    Reload,
}

pub(super) fn conflict_choices(ui: &mut Ui) -> Option<Command> {
    caption(ui, "保留本地改动将覆盖冲突字段，重新载入会丢弃当前草稿。");
    let mut command = None;
    ui.horizontal_wrapped(|ui| {
        if ui.button("保留本地改动").clicked() {
            command = Some(Command::KeepLocal);
        }
        if ui.button("重新载入最新任务").clicked() {
            command = Some(Command::Reload);
        }
    });
    ui.separator();
    command
}

struct Choice {
    revision: i32,
    checked: bool,
}

#[derive(Default)]
struct Batch {
    choices: HashMap<String, Choice>,
    priority: Option<u8>,
    preview: Option<BulkAction>,
}

impl Batch {
    fn new(tasks: &[&Task]) -> Self {
        let mut batch = Self::default();
        for t in tasks.iter().filter(|t| !t.missing_from_platform()) {
            batch.choices.insert(
                t.id.clone(),
                Choice {
                    revision: t.revision,
                    checked: false,
                },
            );
        }
        batch
    }

    // Compare the whole eligible set, including rows outside the scroll viewport.
    // Sorting alone is harmless. Never silently shrink a confirmed selection.
    fn current(&self, tasks: &[&Task]) -> bool {
        let mut count = 0;
        for t in tasks.iter().filter(|t| !t.missing_from_platform()) {
            count += 1;
            if self
                .choices
                .get(&t.id)
                .is_none_or(|c| c.revision != t.revision)
            {
                return false;
            }
        }
        count == self.choices.len()
    }

    fn count(&self) -> usize {
        self.choices.values().filter(|c| c.checked).count()
    }

    fn row(&mut self, ui: &mut Ui, t: &Task, now: DateTime<Utc>) {
        ui.push_id((&t.id, t.revision), |ui| {
            ui.spacing_mut().interact_size.y = view::ROW_HEIGHT;
            ui.horizontal(|ui| {
                let Some(choice) = self.choices.get_mut(&t.id) else {
                    caption(ui, "历史");
                    view::row(ui, t, false, now);
                    return;
                };
                let editable = self.preview.is_none();
                ui.add_enabled(editable, egui::Checkbox::new(&mut choice.checked, ""))
                    .on_hover_text("选择此任务");
                if view::row(ui, t, choice.checked, now) && editable {
                    choice.checked = !choice.checked;
                }
            });
        });
    }

    fn panel(&mut self, ui: &mut Ui, tasks: &[&Task]) -> Option<Command> {
        if let Some(action) = &self.preview {
            let count = self.count();
            let label = match action {
                BulkAction::Complete => "批量完成".to_owned(),
                BulkAction::Pending => "批量恢复待办".to_owned(),
                BulkAction::Priority(Some(p)) => format!("优先级设为 P{p}"),
                BulkAction::Priority(None) => "恢复自动优先级".to_owned(),
            };
            ui.heading("操作预览");
            ui.colored_label(BLUE, format!("{label} · {count} 项"));
            caption(
                ui,
                "请核对以下任务。相同值会跳过，只可撤销最近一次批量更改。",
            );
            let mut command = None;
            ui.horizontal(|ui| {
                if ui.button("返回选择").clicked() {
                    self.preview = None;
                } else if ui.add(primary("确认执行")).clicked() {
                    command = Some(Command::Apply);
                }
            });
            for t in tasks {
                if self.choices.get(&t.id).is_some_and(|c| c.checked) {
                    describe(ui, t);
                }
            }
            return command;
        }

        ui.heading("批量管理");
        caption(ui, "勾选或点击清单中的任务，再选择操作预览。");
        let skipped = tasks.len() - self.choices.len();
        if skipped > 0 {
            ui.colored_label(AMBER, format!("已跳过 {skipped} 项历史任务"));
        }
        ui.horizontal(|ui| {
            if ui.button("全选当前筛选").clicked() {
                for choice in self.choices.values_mut() {
                    choice.checked = true;
                }
            }
            if ui.button("取消选择").clicked() {
                for choice in self.choices.values_mut() {
                    choice.checked = false;
                }
            }
        });
        ui.separator();
        ui.add_enabled_ui(self.count() > 0, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("批量完成").clicked() {
                    self.preview = Some(BulkAction::Complete);
                }
                if ui.button("批量恢复待办").clicked() {
                    self.preview = Some(BulkAction::Pending);
                }
            });
            ui.separator();
            caption(ui, "优先级");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.priority, None, "自动");
                for p in 1..=4 {
                    ui.selectable_value(&mut self.priority, Some(p), format!("P{p}"));
                }
            });
            if ui.button("批量设优先级").clicked() {
                self.preview = Some(BulkAction::Priority(self.priority));
            }
        });
        None
    }
}

fn describe(ui: &mut Ui, t: &Task) {
    ui.separator();
    ui.label(RichText::new(&t.title).strong());
    let platform = platform_name(&t.platform_id);
    let course = if t.course_name.is_empty() {
        "未填写课程"
    } else {
        &t.course_name
    };
    let origin = if t.source == Source::Manual {
        "手动"
    } else {
        "采集"
    };
    caption(ui, &format!("{origin} · {platform} · {course}"));
    let short_id: String = t.id.chars().take(8).collect();
    caption(ui, &format!("编号 {short_id} · 版本 {}", t.revision));
}

impl Management {
    pub(super) fn active(&self) -> bool {
        !matches!(self.mode, Mode::Browse)
    }

    pub(super) fn reset(&mut self) {
        self.mode = Mode::Browse;
        self.notice.clear();
    }

    pub(super) fn validate(&mut self, tasks: &[&Task], selected: Option<&Task>) -> bool {
        let valid = match &self.mode {
            Mode::Browse => true,
            Mode::Batch(batch) => batch.current(tasks),
            Mode::Delete(id, revision) => selected.is_some_and(|t| {
                t.source == Source::Manual && t.id == *id && t.revision == *revision
            }),
        };
        if !valid {
            self.mode = Mode::Browse;
            self.notice = "清单或选择已变化，请重新操作".into();
        }
        valid
    }

    pub(super) fn bar(
        &mut self,
        ui: &mut Ui,
        tasks: &[&Task],
        editing: bool,
        shortcuts: impl FnOnce(&mut Ui),
    ) -> Option<Command> {
        let mut command = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().interact_size.y = 26.;
            if ui.available_width() < 530. {
                ui.spacing_mut().item_spacing.x = 6.;
                ui.spacing_mut().button_padding = egui::vec2(7., 4.);
            }
            match &self.mode {
                Mode::Batch(batch) => {
                    ui.colored_label(BLUE, format!("已选 {} 项", batch.count()));
                    if ui.button("退出批量").clicked() {
                        self.reset();
                    }
                }
                Mode::Browse => {
                    if ui
                        .add_enabled(!editing && !tasks.is_empty(), egui::Button::new("批量管理"))
                        .clicked()
                    {
                        self.notice.clear();
                        self.mode = Mode::Batch(Batch::new(tasks));
                    }
                    // Presets can restore a filter even when the current list is empty.
                    if !editing && !self.active() {
                        shortcuts(ui);
                    }
                    if self.undo.is_some()
                        && ui
                            .add_enabled(!editing, egui::Button::new("撤销上次批量"))
                            .clicked()
                    {
                        command = Some(Command::Undo);
                    }
                    if !self.notice.is_empty() {
                        let text = RichText::new(&self.notice).size(13.).color(MUTED);
                        ui.add(egui::Label::new(text).truncate())
                            .on_hover_text(&self.notice);
                    }
                }
                Mode::Delete(..) => caption(ui, "正在确认删除，切换任务将取消操作"),
            }
        });
        command
    }

    pub(super) fn row(&mut self, ui: &mut Ui, t: &Task, on: bool, now: DateTime<Utc>) -> bool {
        if let Mode::Batch(batch) = &mut self.mode {
            batch.row(ui, t, now);
            false
        } else {
            view::row(ui, t, on, now)
        }
    }

    pub(super) fn delete_button(&mut self, ui: &mut Ui, t: &Task) {
        if t.source == Source::Manual
            && ui
                .push_id((&t.id, t.revision), |ui| {
                    ui.button(RichText::new("删除手动任务").color(RED))
                        .clicked()
                })
                .inner
        {
            self.mode = Mode::Delete(t.id.clone(), t.revision);
        }
    }

    pub(super) fn panel(
        &mut self,
        ui: &mut Ui,
        tasks: &[&Task],
        selected: Option<&Task>,
    ) -> Option<Command> {
        match &mut self.mode {
            Mode::Batch(batch) => batch.panel(ui, tasks),
            Mode::Delete(..) => {
                let task = selected?;
                ui.heading("删除手动任务？");
                ui.colored_label(RED, "此任务及其提醒将永久删除，无法撤销。");
                describe(ui, task);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("取消删除").clicked() {
                        self.reset();
                    } else if ui.button(RichText::new("确认删除").color(RED)).clicked() {
                        return Some(Command::Delete);
                    }
                    None
                })
                .inner
            }
            Mode::Browse => None,
        }
    }

    fn commit(
        &mut self,
        repo: &mut Repository,
        command: Command,
        now: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        self.notice.clear();
        match (command, std::mem::take(&mut self.mode)) {
            (Command::Apply, Mode::Batch(batch)) => {
                let action = batch.preview.ok_or(StoreError::Conflict)?;
                let items: Vec<_> = batch
                    .choices
                    .into_iter()
                    .filter(|(_, choice)| choice.checked)
                    .map(|(id, choice)| (id, choice.revision))
                    .collect();
                if items.is_empty() {
                    return Err(StoreError::Conflict);
                }
                let undo = repo.apply_bulk(&items, action, now)?;
                if undo.is_empty() {
                    self.notice = "本次没有需要更改的任务".into();
                } else {
                    self.notice = format!("已更改 {} 项", undo.len());
                    self.undo = Some(undo);
                }
            }
            (Command::Undo, Mode::Browse) => {
                let undo = self.undo.as_ref().ok_or(StoreError::Conflict)?;
                if let Err(e) = repo.undo_bulk(undo, now) {
                    if matches!(e, StoreError::Conflict) {
                        self.undo = None;
                    }
                    return Err(e);
                }
                self.notice = format!("已撤销 {} 项", undo.len());
                self.undo = None;
            }
            (Command::Delete, Mode::Delete(id, revision)) => {
                repo.delete(&id, revision)?;
                self.notice = "已删除手动任务".into();
            }
            _ => return Err(StoreError::Conflict),
        }
        Ok(())
    }
}

impl Dashboard {
    fn commit_management(
        &mut self,
        command: Command,
        now: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        // Recheck after the toolbar and against the latest stored sources. The
        // write still uses the original revisions, even if a second writer races.
        if !matches!(command, Command::Undo) {
            let latest = self.repo.list()?;
            let tasks = self.filter.apply(&latest, now, &Local);
            let selected = tasks.iter().copied().find(|t| t.id == self.selected);
            if !self.management.validate(&tasks, selected) {
                return Err(StoreError::Conflict);
            }
        }
        self.management.commit(&mut self.repo, command, now)
    }

    pub(super) fn run_management(&mut self, command: Command, now: DateTime<Utc>) {
        match command {
            Command::KeepLocal => self.save_editor(true),
            Command::Reload => self.reload_editor(),
            _ if self.editor.is_some() || self.panel.inbox_open => self.management.reset(),
            _ => {
                self.error.clear();
                if let Err(e) = self.commit_management(command, now) {
                    self.error = e.to_string();
                }
                self.reveal_selection = true;
                self.refresh();
            }
        }
    }
}
