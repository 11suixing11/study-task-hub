use super::*;
use chrono::{DateTime, Datelike, NaiveDateTime, TimeZone, Timelike, offset::MappedLocalTime};

#[cfg(test)]
mod tests;

pub struct Editor {
    pub original: Option<Task>,
    pub fields: Draft,
    pub time: String,
    pub address: String,
    pub previous: String,
    pub unreadable: bool,
    // 未编辑时沿用原始 f64，主动清空时才写入 None。
    progress_input: Option<String>,
}

const MINUTES: &str = "%Y-%m-%d %H:%M";
const SECONDS: &str = "%Y-%m-%d %H:%M:%S%.f";
const TIME_ERROR: &str = "请填写有效的本地时间，如 2027-01-03 18:00，可加秒";
const PROGRESS_ERROR: &str = "进度请填写 0 到 100 之间的数字，或留空";

fn local_text(time: DateTime<Utc>) -> String {
    let local = time.with_timezone(&Local);
    let format = if local.second() == 0 && local.nanosecond() == 0 {
        MINUTES
    } else {
        SECONDS
    };
    local.format(format).to_string()
}

fn resolve_local<T: TimeZone>(
    result: MappedLocalTime<DateTime<T>>,
) -> Result<DateTime<Utc>, &'static str> {
    match result {
        MappedLocalTime::Single(time) => Ok(time.to_utc()),
        MappedLocalTime::None => Err("本地时间不存在，请避开夏令时跳转时段"),
        MappedLocalTime::Ambiguous(..) => Err("本地时间重复，请避开夏令时回拨时段"),
    }
}

impl Editor {
    pub fn new(original: Option<&Task>, platform: &str) -> Self {
        let fields = original.map(Draft::from).unwrap_or_else(|| Draft {
            platform_id: if platform.is_empty() {
                "chaoxing"
            } else {
                platform
            }
            .into(),
            ..Default::default()
        });
        let time = fields.deadline_utc.map(local_text).unwrap_or_default();
        Self {
            original: original.cloned(),
            fields,
            time,
            address: String::new(),
            previous: String::new(),
            unreadable: false,
            progress_input: None,
        }
    }

    fn progress(&self) -> Result<Option<f64>, &'static str> {
        let value = match self.progress_input.as_deref().map(str::trim) {
            None => self.fields.progress_percent,
            Some("") => None,
            Some(input) => {
                let number = input.strip_suffix(['%', '％']).unwrap_or(input).trim_end();
                if !number.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                    return Err(PROGRESS_ERROR);
                }
                Some(number.parse().map_err(|_| PROGRESS_ERROR)?)
            }
        };
        if value.is_some_and(|p| !(0.0..=100.0).contains(&p)) {
            return Err(PROGRESS_ERROR);
        }
        Ok(value)
    }

    fn deadline(&self) -> Result<Option<DateTime<Utc>>, &'static str> {
        if self.fields.deadline_kind != DeadlineKind::Known {
            return Ok(None);
        }
        let text = self.time.trim();
        let naive = NaiveDateTime::parse_from_str(text, MINUTES)
            .or_else(|_| NaiveDateTime::parse_from_str(text, SECONDS))
            .map_err(|_| TIME_ERROR)?;
        if !(1..=9999).contains(&naive.year())
            || naive.nanosecond() >= 1_000_000_000
            || text
                .split_once('.')
                .is_some_and(|(_, digits)| digits.len() > 9)
        {
            return Err(TIME_ERROR);
        }
        // 夏令时回拨时，同一个本地时间可能对应两个时刻。原值已有明确的 UTC。
        if let Some(original) = self.fields.deadline_utc
            && original.with_timezone(&Local).naive_local() == naive
        {
            return Ok(Some(original));
        }
        resolve_local(Local.from_local_datetime(&naive)).map(Some)
    }

    pub fn draft(&self) -> Result<Draft, &'static str> {
        let mut d = self.fields.clone();
        d.deadline_utc = self.deadline()?;
        if let (Some(start), Some(end)) = (d.begin_utc, d.deadline_utc)
            && end < start
        {
            return Err("截止时间不能早于开放时间");
        }
        d.progress_percent = self.progress()?;
        if d.score_text.encode_utf16().count() > 200 {
            return Err("成绩最多 200 个字符，部分符号占两个字符");
        }
        Ok(d)
    }

    fn draw_deadline(&mut self, ui: &mut Ui) {
        let synced = self
            .original
            .as_ref()
            .filter(|t| t.source != Source::Manual && t.overrides & overrides::DEADLINE == 0);
        let label = match synced.map(|t| t.deadline_evidence) {
            Some(Evidence::InferredYear) => "截止时间（本地） · 原年份为推定",
            Some(Evidence::RemainingTime) => "截止时间（本地） · 原值为估算",
            _ => "截止时间（本地）",
        };
        caption(ui, label);
        ui.horizontal_wrapped(|ui| {
            for (kind, label) in [
                (DeadlineKind::Unknown, "待填写"),
                (DeadlineKind::Known, "指定日期"),
                (DeadlineKind::None, "无截止"),
            ] {
                ui.selectable_value(&mut self.fields.deadline_kind, kind, label);
            }
        });
        if self.fields.deadline_kind == DeadlineKind::Known {
            ui.add(egui::TextEdit::singleline(&mut self.time).hint_text("2027-01-03 18:00"))
                .on_hover_text("可精确到秒，例如 2027-01-03 18:00:30");
        }
        let Some(task) = &self.original else { return };
        if task.deadline_kind != self.fields.deadline_kind
            || self.deadline() != Ok(task.deadline_utc)
        {
            self.fields.confirm_deadline = false;
            ui.horizontal_wrapped(|ui| {
                if ui.button("恢复原截止").clicked() {
                    self.fields.deadline_kind = task.deadline_kind;
                    self.time = task.deadline_utc.map(local_text).unwrap_or_default();
                }
                match task.deadline_kind {
                    DeadlineKind::Known => {
                        if let Some(time) = task.deadline_utc {
                            caption(ui, &local_text(time));
                        }
                    }
                    DeadlineKind::Unknown => caption(ui, "待填写"),
                    DeadlineKind::None => caption(ui, "无截止"),
                }
            });
        } else if synced.is_some() && task.deadline_kind != DeadlineKind::Unknown {
            ui.checkbox(
                &mut self.fields.confirm_deadline,
                "确认原截止，不再跟随同步",
            );
        }
    }

    fn draw_progress(&mut self, ui: &mut Ui) {
        ui.columns(2, |columns| {
            let mut progress = self.progress_input.clone().unwrap_or_else(|| {
                self.fields
                    .progress_percent
                    .map(|p| p.to_string())
                    .unwrap_or_default()
            });
            caption(&mut columns[0], "进度（%）");
            if columns[0]
                .add(
                    egui::TextEdit::singleline(&mut progress)
                        .hint_text("0–100，可留空")
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                self.progress_input = Some(progress);
            }
            caption(&mut columns[1], "成绩（可选）");
            columns[1].add(
                egui::TextEdit::singleline(&mut self.fields.score_text)
                    .hint_text("如 A+ 或 85/100")
                    .desired_width(f32::INFINITY),
            );
        });
    }

    pub fn draw(&mut self, ui: &mut Ui) -> (bool, bool) {
        ui.spacing_mut().item_spacing = egui::vec2(6., 5.);
        ui.spacing_mut().button_padding = egui::vec2(8., 4.);
        ui.spacing_mut().text_edit_width = ui.available_width() - 10.;
        let actions = ui.horizontal(|ui| {
            let heading = if self.original.is_some() {
                "编辑任务"
            } else {
                "新建任务"
            };
            ui.label(RichText::new(heading).size(18.).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                (
                    ui.add(primary("保存任务")).clicked(),
                    ui.button("取消").clicked(),
                )
            })
            .inner
        });
        caption(ui, "任务名称");
        ui.text_edit_singleline(&mut self.fields.title);
        caption(ui, "来源平台");
        ui.add_enabled_ui(
            self.original
                .as_ref()
                .is_none_or(|t| t.source == Source::Manual),
            |ui| {
                egui::ComboBox::from_id_salt("platform")
                    .width(ui.available_width())
                    .selected_text(platform_name(&self.fields.platform_id))
                    .show_ui(ui, |ui| {
                        for &(id, name) in PLATFORMS {
                            ui.selectable_value(&mut self.fields.platform_id, id.into(), name);
                        }
                    });
            },
        );
        caption(ui, "课程");
        ui.text_edit_singleline(&mut self.fields.course_name);
        self.draw_deadline(ui);
        caption(ui, "优先级");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.fields.priority_override, None, "自动");
            for i in 1..=4 {
                ui.selectable_value(&mut self.fields.priority_override, Some(i), format!("P{i}"));
            }
        });
        self.draw_progress(ui);
        caption(ui, "官网任务链接（可选）");
        if self.unreadable {
            ui.colored_label(RED, "旧链接无法解密，留空将保留原数据");
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.address)
                .hint_text("https://")
                .password(true),
        );
        caption(ui, "备注");
        ui.add(egui::TextEdit::multiline(&mut self.fields.notes).desired_rows(2));
        actions.inner
    }
}
