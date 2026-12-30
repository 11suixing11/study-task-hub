//! Read both notification preferences on open and save them together only on request.
use super::{BLUE, RED, Repository, Ui, caption, egui, primary};

type Hours = Option<(u16, u16)>;

fn clock(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn minutes(text: &str) -> Option<u16> {
    fn pair(text: &str) -> Option<u16> {
        if text.len() != 2 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse().ok()
    }

    let (hour, minute) = text.split_once(':')?;
    let (hour, minute) = (pair(hour)?, pair(minute)?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

#[derive(Clone)]
struct Draft {
    enabled: bool,
    start: String,
    end: String,
    hide_titles: bool,
    save_failed: bool,
}

impl Draft {
    fn new(hours: Hours, hide_titles: bool) -> Self {
        let (start, end) = hours.unwrap_or((22 * 60, 8 * 60));
        Self {
            enabled: hours.is_some(),
            start: clock(start),
            end: clock(end),
            hide_titles,
            save_failed: false,
        }
    }

    fn hours(&self) -> Result<Hours, &'static str> {
        if !self.enabled {
            return Ok(None);
        }
        let start = minutes(&self.start).ok_or("开始时间无效，请填写 00:00 至 23:59")?;
        let end = minutes(&self.end).ok_or("结束时间无效，请填写 00:00 至 23:59")?;
        if start == end {
            return Err("开始和结束时间不能相同");
        }
        Ok(Some((start, end)))
    }
}

#[derive(Clone, Default)]
enum Dialog {
    // Neither read failure may offer to overwrite preferences with defaults.
    #[default]
    HoursUnavailable,
    PrivacyUnavailable,
    Editing(Draft),
}

enum Action {
    Retry,
    Save(Hours),
    Cancel,
}

impl Dialog {
    fn load(repo: &Repository) -> Self {
        let Ok(hours) = repo.quiet_hours() else {
            return Self::HoursUnavailable;
        };
        let Ok(hide_titles) = repo.hide_notification_titles() else {
            return Self::PrivacyUnavailable;
        };
        Self::Editing(Draft::new(hours, hide_titles))
    }

    fn draw(&mut self, ui: &mut Ui) -> Option<Action> {
        ui.set_width(392.);
        ui.heading("安静时段");
        let message = match self {
            Self::Editing(draft) => return draft.draw(ui),
            Self::HoursUnavailable => "无法读取安静时段，请重试。",
            Self::PrivacyUnavailable => "无法读取通知隐私设置，请重试。",
        };
        ui.colored_label(RED, message);
        ui.horizontal(|ui| {
            if ui.button("重试").clicked() {
                Some(Action::Retry)
            } else {
                ui.button("取消").clicked().then_some(Action::Cancel)
            }
        })
        .inner
    }
}

impl Draft {
    fn draw(&mut self, ui: &mut Ui) -> Option<Action> {
        caption(ui, "仅影响本程序运行期间的 系统通知。");
        if ui.checkbox(&mut self.enabled, "启用安静时段").changed() {
            self.save_failed = false;
        }
        caption(ui, "本地时间（HH:MM），结束早于开始表示跨到次日。");
        ui.add_enabled_ui(self.enabled, |ui| {
            ui.horizontal(|ui| {
                for (label, value) in [("开始", &mut self.start), ("结束", &mut self.end)] {
                    ui.label(label);
                    let edit = egui::TextEdit::singleline(value)
                        .id_salt(("quiet_hours", label))
                        .desired_width(78.)
                        .hint_text("HH:MM");
                    if ui.add(edit).changed() {
                        self.save_failed = false;
                    }
                }
            });
        });
        let hours = self.hours();
        match hours {
            Err(message) => {
                ui.colored_label(RED, message);
            }
            Ok(Some((start, end))) => {
                let day = if start > end { "次日 " } else { "" };
                ui.colored_label(
                    BLUE,
                    format!("每天 {} 起暂停，{day}{} 起恢复。", self.start, self.end),
                );
            }
            Ok(None) => caption(ui, "关闭后，提醒仍由「系统通知」开关控制。"),
        }
        caption(ui, "时段内暂停发送，未到提醒时间也不会提前发送。");
        ui.separator();
        if ui.checkbox(&mut self.hide_titles, "隐藏任务标题").changed() {
            self.save_failed = false;
        }
        caption(ui, "仅在 系统通知中隐藏标题，清单中的标题照常显示。");
        caption(ui, "安静时段关闭时也可单独开启此选项。");
        ui.separator();
        caption(ui, "保存后生效，取消会放弃修改。通知总开关保持不变。");
        if self.save_failed {
            ui.colored_label(RED, "保存失败，已保留本次修改，请重试。");
        }
        ui.horizontal(|ui| {
            let save = ui.add_enabled(hours.is_ok(), primary("保存")).clicked();
            if ui.button("取消").clicked() {
                Some(Action::Cancel)
            } else if save {
                hours.ok().map(Action::Save)
            } else {
                None
            }
        })
        .inner
    }
}

pub(super) fn show(ui: &mut Ui, repo: &mut Repository) {
    let id = egui::Id::unique("quiet_hours_dialog");
    let mut dialog = if ui.button("安静时段").clicked() {
        Dialog::load(repo)
    } else if let Some(dialog) = ui.ctx().data_mut(|data| data.remove_temp::<Dialog>(id)) {
        dialog
    } else {
        return;
    };
    let response = egui::Modal::new(id).show(ui.ctx(), |ui| dialog.draw(ui));
    let action = if response.should_close() {
        Some(Action::Cancel)
    } else {
        response.inner
    };
    if let Some(action) = action {
        ui.ctx().request_repaint();
        match action {
            Action::Cancel => return,
            Action::Retry => dialog = Dialog::load(repo),
            Action::Save(hours) => {
                if let Dialog::Editing(draft) = &mut dialog {
                    if repo
                        .set_notification_preferences(hours, draft.hide_titles)
                        .is_ok()
                    {
                        return;
                    }
                    draft.save_failed = true;
                }
            }
        }
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, dialog));
}

#[cfg(test)]
mod tests;
