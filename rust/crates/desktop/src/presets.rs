//! The window owns a snapshot. Only an explicit Apply changes the dashboard filter.
use super::*;
use std::collections::HashMap;
use study_task_store::SavedFilter;

#[cfg(test)]
mod tests;

#[derive(Clone, Default)]
struct Presets {
    name: String,
    saved: Option<Vec<SavedFilter>>,
    courses: Option<HashMap<String, String>>,
    confirm: Option<SavedFilter>,
    notice: Option<(Color32, &'static str)>,
}

enum Selection {
    Apply(Filter),
    Delete(SavedFilter),
}

pub(super) fn show(ui: &mut Ui, repo: &mut Repository, filter: &mut Filter) {
    let id = egui::Id::unique("task_list_saved_filters");
    let mut window = ui.ctx().data_mut(|data| data.remove_temp::<Presets>(id));
    if ui.button("常用筛选").clicked() && window.is_none() {
        window = Some(Presets {
            saved: repo.saved_filters().ok(),
            ..Default::default()
        });
    }
    let Some(mut window) = window else {
        return;
    };
    let mut open = true;
    let mut close = false;
    egui::Window::new("常用筛选")
        .open(&mut open)
        .default_width(440.)
        .resizable(false)
        .collapsible(false)
        .show(ui.ctx(), |ui| {
            ui.set_width(440.);
            ui.spacing_mut().item_spacing.y = 5.;
            close = window.draw(ui, repo, filter);
        });
    if open && !close {
        ui.ctx().data_mut(|data| data.insert_temp(id, window));
    } else {
        ui.ctx().request_repaint();
    }
}

impl Presets {
    fn draw(&mut self, ui: &mut Ui, repo: &mut Repository, filter: &mut Filter) -> bool {
        if let Some(item) = &self.confirm {
            ui.label(RichText::new(format!("删除「{}」？", item.name)).strong());
            self.summary(ui, &item.filter);
            caption(ui, "只删除这组常用筛选，当前筛选和任务会保留。");
            let (cancel, delete) = ui
                .horizontal(|ui| {
                    (
                        ui.button("取消删除").clicked(),
                        ui.button(RichText::new("确认删除").color(RED)).clicked(),
                    )
                })
                .inner;
            if delete {
                self.notice = Some(if repo.delete_filter(item).is_ok() {
                    (GREEN, "已删除常用筛选")
                } else {
                    (RED, "删除失败，记录可能已变化，请重新核对。")
                });
                self.saved = repo.saved_filters().ok();
            }
            if cancel || delete {
                self.confirm = None;
            }
            return false;
        }
        let Some(saved) = &self.saved else {
            ui.colored_label(RED, "无法读取常用筛选，请重试。");
            if ui.button("重试").clicked() {
                self.saved = repo.saved_filters().ok();
            }
            return false;
        };

        // Course names are display hints only. Never resolve a saved key by name.
        if self.courses.is_none()
            && (!filter.course_key.is_empty()
                || saved.iter().any(|item| !item.filter.course_key.is_empty()))
        {
            let mut names = HashMap::new();
            if let Ok(tasks) = repo.list() {
                for task in tasks {
                    let key = task.course_key();
                    names.entry(key).or_insert(task.course_name);
                }
            }
            self.courses = Some(names);
        }
        ui.horizontal(|ui| {
            ui.strong("当前筛选");
            caption(ui, "搜索内容和筛选条件仅保存在本机。");
        });
        self.summary(ui, filter);
        let save = ui
            .horizontal(|ui| {
                let name = egui::TextEdit::singleline(&mut self.name)
                    .id_salt("preset_name")
                    .hint_text("筛选名称（1–24 个字符）")
                    .desired_width(290.);
                if ui.add(name).changed() {
                    self.notice = None;
                }
                ui.add(primary("保存当前筛选")).clicked()
            })
            .inner;
        if let Some((color, message)) = self.notice {
            ui.colored_label(color, message);
        }
        ui.separator();
        let close = ui
            .horizontal(|ui| {
                ui.strong(format!("已保存 {}/12 组", saved.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.button("关闭").clicked()
                })
                .inner
            })
            .inner;
        let selection = self.list(ui, saved);
        if save {
            self.save(repo, filter);
        }
        match selection {
            Some(Selection::Apply(selected)) => {
                *filter = selected;
                return true;
            }
            Some(Selection::Delete(item)) => {
                self.confirm = Some(item);
                self.notice = None;
            }
            None => {}
        }
        close
    }

    fn list(&self, ui: &mut Ui, saved: &[SavedFilter]) -> Option<Selection> {
        let mut selection = None;
        egui::ScrollArea::vertical()
            .id_salt("saved_filter_list")
            .max_height(280.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for item in saved {
                    ui.push_id(&item.name, |ui| {
                        ui.horizontal(|ui| {
                            let width = ui.available_width() - 120.;
                            ui.allocate_ui(egui::vec2(width, 30.), |ui| {
                                let label = RichText::new(&item.name).strong();
                                ui.add(egui::Label::new(label).truncate())
                                    .on_hover_text(&item.name);
                            });
                            if ui.button("应用").clicked() {
                                selection = Some(Selection::Apply(item.filter.clone()));
                            }
                            if ui.button(RichText::new("删除").color(RED)).clicked() {
                                selection = Some(Selection::Delete(item.clone()));
                            }
                        });
                        self.summary(ui, &item.filter);
                        ui.separator();
                    });
                }
            });
        selection
    }

    fn save(&mut self, repo: &mut Repository, filter: &Filter) {
        let name = self.name.trim();
        self.notice = Some(if !(1..=24).contains(&name.chars().count()) {
            (RED, "请输入 1–24 个字符的筛选名称")
        } else if filter.search.chars().count() > 200 {
            (RED, "搜索内容超过 200 个字符，请缩短后再保存。")
        } else {
            let result = repo.save_filter(name, filter);
            self.saved = repo.saved_filters().ok();
            match result {
                Ok(()) => {
                    self.name.clear();
                    (GREEN, "已保存当前筛选")
                }
                Err(StoreError::Conflict) => (RED, "该名称已存在，请换一个名称。"),
                Err(_) if self.saved.as_ref().is_some_and(|items| items.len() >= 12) => {
                    (RED, "最多保存 12 组，请先删除一组。")
                }
                Err(_) => (RED, "保存失败，请检查筛选条件后重试。"),
            }
        });
    }

    fn summary(&self, ui: &mut Ui, filter: &Filter) {
        let status = match filter.status {
            StatusFilter::All => "全部状态",
            StatusFilter::Active => "待办",
            StatusFilter::Exact(State::Pending) => "仅待办状态",
            StatusFilter::Exact(State::Completed) => "已完成",
            StatusFilter::Exact(State::Ignored) => "已忽略",
            StatusFilter::Exact(State::Returned) => "被打回",
            StatusFilter::Exact(State::NeedsReview) => "待核对",
        };
        let time = match filter.time {
            TimeFilter::All => "全部时间".into(),
            TimeFilter::Today => "今天截止".into(),
            TimeFilter::Next24Hours => "24 小时内".into(),
            TimeFilter::Next7Days => "未来 7 天".into(),
            TimeFilter::Next30Days => "未来 30 天".into(),
            TimeFilter::Overdue => "已逾期".into(),
            TimeFilter::NoDeadline => "无截止时间".into(),
            TimeFilter::Unknown => "时间未知".into(),
            TimeFilter::Custom(Some(a), Some(b)) => format!("{a} 至 {b}"),
            TimeFilter::Custom(Some(a), None) => format!("{a} 起"),
            TimeFilter::Custom(None, Some(b)) => format!("截至 {b}"),
            TimeFilter::Custom(None, None) => "日期范围无效".into(),
        };
        let sort = match filter.sort {
            Sort::Priority => "优先级排序",
            Sort::Deadline => "截止时间排序",
            Sort::Updated => "最近更新",
        };
        caption(ui, &format!("{status} · {time} · {sort}"));
        let platform = if filter.platform.is_empty() {
            "全部平台"
        } else {
            platform_name(&filter.platform)
        };
        let course = if filter.course_key.is_empty() {
            "全部课程"
        } else {
            match self
                .courses
                .as_ref()
                .and_then(|names| names.get(&filter.course_key))
                .map(String::as_str)
            {
                Some("") => "未填写课程",
                Some(name) => name,
                None => "已指定课程（名称不可用）",
            }
        };
        let detail = if filter.search.is_empty() {
            format!("{platform} · {course}")
        } else {
            format!("{platform} · {course} · 搜索「{}」", filter.search)
        };
        let text = RichText::new(&detail).size(13.).color(MUTED);
        ui.add(egui::Label::new(text).truncate())
            .on_hover_text(detail);
    }
}
