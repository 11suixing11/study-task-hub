//! Keep edits in egui until both local calendar bounds are valid and explicitly applied.
use super::*;
use chrono::NaiveDate;

const PRESETS: [(TimeFilter, &str); 8] = [
    (TimeFilter::All, "全部时间"),
    (TimeFilter::Today, "今天截止"),
    (TimeFilter::Next24Hours, "24 小时内"),
    (TimeFilter::Next7Days, "未来 7 天"),
    (TimeFilter::Next30Days, "未来 30 天"),
    (TimeFilter::Overdue, "已逾期"),
    (TimeFilter::NoDeadline, "无截止时间"),
    (TimeFilter::Unknown, "时间未知"),
];

fn bound(text: &str, error: &'static str) -> Result<Option<NaiveDate>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let date = text.parse::<NaiveDate>().map_err(|_| error)?;
    // Chrono also accepts unpadded fields and signed years.
    if !(1..=9999).contains(&date.year()) || date.to_string() != text {
        return Err(error);
    }
    Ok(Some(date))
}

pub(super) fn parse_range(start: &str, end: &str) -> Result<TimeFilter, &'static str> {
    let start = bound(start, "起始日期无效，请按 YYYY-MM-DD 填写")?;
    let end = bound(end, "结束日期无效，请按 YYYY-MM-DD 填写")?;
    match (start, end) {
        (None, None) => Err("请至少填写一个日期"),
        (Some(a), Some(b)) if a > b => Err("起始日期不能晚于结束日期"),
        _ => Ok(TimeFilter::Custom(start, end)),
    }
}

#[derive(Clone, Default)]
pub(super) struct DateDraft {
    start: String,
    end: String,
    error: Option<&'static str>,
    original: TimeFilter,
    was_filtered: bool,
}

impl DateDraft {
    fn new(time: TimeFilter) -> Self {
        let (start, end) = match time {
            TimeFilter::Custom(start, end) => (start, end),
            _ => (None, None),
        };
        Self {
            start: start.map(|d| d.to_string()).unwrap_or_default(),
            end: end.map(|d| d.to_string()).unwrap_or_default(),
            original: time,
            ..Default::default()
        }
    }
}

// The sidebar and toolbar belong to different Uis in the same dashboard.
fn draft_id() -> egui::Id {
    egui::Id::unique("task_list_custom_dates")
}

pub(super) fn discard(ui: &Ui) {
    ui.ctx()
        .data_mut(|data| data.remove::<DateDraft>(draft_id()));
}

pub(super) fn take(ui: &Ui, f: &Filter) -> Option<DateDraft> {
    // Presets and the empty list can replace the filter after the toolbar has been drawn.
    // Compare both bounds before drawing Apply so an old edit cannot replace a restored date.
    // Only an editor still open at the end of this frame stores its draft again.
    ui.ctx()
        .data_mut(|data| data.remove_temp::<DateDraft>(draft_id()))
        .filter(|d| d.original == f.time && !(d.was_filtered && unfiltered(f)))
}

pub(super) fn menu(ui: &mut Ui, time: &mut TimeFilter, draft: &mut Option<DateDraft>) {
    let selected = PRESETS
        .iter()
        .find(|(value, _)| *value == *time)
        .map_or("自定义日期", |(_, label)| *label);
    egui::ComboBox::from_id_salt("time")
        .width(112.)
        .height(350.)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            let custom = matches!(*time, TimeFilter::Custom(..));
            if ui
                .add(egui::Button::selectable(custom, "自定义日期…"))
                .clicked()
            {
                draft.get_or_insert_with(|| DateDraft::new(*time));
            }
            for (value, label) in PRESETS {
                if ui.selectable_value(time, value, label).clicked() {
                    *draft = None;
                }
            }
        });
}

pub(super) fn details(ui: &mut Ui, f: &mut Filter, draft: Option<DateDraft>) {
    if let TimeFilter::Custom(start, end) = f.time {
        let summary = match (start, end) {
            (Some(a), Some(b)) => format!("已生效：{a} 至 {b}（含首尾）"),
            (Some(a), None) => format!("已生效：{a} 起（含当天）"),
            (None, Some(b)) => format!("已生效：截至 {b}（含当天）"),
            (None, None) => "日期范围无效".into(),
        };
        let clear = ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(summary).size(13.).color(BLUE));
            ui.button("清除日期").clicked()
        });
        if clear.inner {
            f.time = TimeFilter::All;
            return;
        }
    }
    let Some(mut draft) = draft else {
        return;
    };
    let (apply, cancel) = ui
        .horizontal_wrapped(|ui| {
            for (name, value) in [("起始", &mut draft.start), ("结束", &mut draft.end)] {
                ui.label(name);
                let input = egui::TextEdit::singleline(value)
                    .id_salt(("custom_date", name))
                    .hint_text("YYYY-MM-DD")
                    .desired_width(106.);
                if ui.add(input).changed() {
                    draft.error = None;
                }
            }
            (ui.button("应用").clicked(), ui.button("取消").clicked())
        })
        .inner;
    if cancel {
        return;
    }
    if apply {
        match parse_range(&draft.start, &draft.end) {
            Ok(time) => {
                f.time = time;
                return;
            }
            Err(error) => draft.error = Some(error),
        }
    }
    if let Some(error) = draft.error {
        ui.colored_label(RED, error);
    } else {
        caption(ui, "按本地日期筛选，包含起止当天，可只填一项");
    }
    draft.was_filtered = !unfiltered(f);
    ui.ctx()
        .data_mut(|data| data.insert_temp(draft_id(), draft));
}
