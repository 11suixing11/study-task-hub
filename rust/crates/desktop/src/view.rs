mod navigation;
mod tasks;

pub use navigation::{sidebar, toolbar};
#[cfg(test)]
pub(crate) use tasks::time_left;
pub use tasks::{Action, ROW_HEIGHT, detail, row};

use super::*;
use artwork::Artwork;
use chrono::{DateTime, Datelike};
use egui::{Align2, FontId, Frame, Margin, Rect, Sense, Stroke, vec2};

pub fn theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    {
        #[cfg(target_os = "windows")]
        let bytes = std::fs::read("C:/Windows/Fonts/msyh.ttc").unwrap_or_else(|_| {
            include_bytes!("../assets/fonts/StudyTaskHubSC-Regular.ttf").to_vec()
        });
        #[cfg(not(target_os = "windows"))]
        let bytes = include_bytes!("../assets/fonts/StudyTaskHubSC-Regular.ttf").to_vec();
        let mut fonts = egui::FontDefinitions::default();
        fonts
            .font_data
            .insert("yahei".into(), egui::FontData::from_owned(bytes).into());
        fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
            .unwrap()
            .insert(0, "yahei".into());
        fonts
            .families
            .get_mut(&egui::FontFamily::Monospace)
            .unwrap()
            .push("yahei".into());
        ctx.set_fonts(fonts);
    }
    ctx.style_mut_of(egui::Theme::Light, |s| {
        s.visuals.override_text_color = Some(INK);
        s.visuals.weak_text_color = Some(MUTED);
        s.visuals.window_corner_radius = 16.into();
        s.visuals.window_fill = Color32::WHITE;
        s.visuals.text_edit_bg_color = Some(PAPER);
        s.visuals.hyperlink_color = BLUE;
        s.visuals.selection.bg_fill = PALE;
        s.visuals.selection.stroke = Stroke::new(1., BLUE);
        s.spacing.interact_size = vec2(30., 30.);
        s.spacing.item_spacing = vec2(8., 8.);
        s.spacing.button_padding = vec2(10., 6.);
        s.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(237, 240, 253);
        s.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(219, 228, 255);
        s.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(206, 218, 255);
        s.visuals.widgets.hovered.fg_stroke.color = BLUE;
        s.visuals.widgets.active.fg_stroke.color = INK;
        s.visuals.widgets.inactive.fg_stroke.color = MUTED;
        s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
        for w in [
            &mut s.visuals.widgets.inactive,
            &mut s.visuals.widgets.hovered,
            &mut s.visuals.widgets.active,
            &mut s.visuals.widgets.open,
        ] {
            w.corner_radius = 11.into();
            w.bg_stroke = Stroke::NONE;
        }
        for (style, size) in [
            (egui::TextStyle::Body, 14.),
            (egui::TextStyle::Button, 14.),
            (egui::TextStyle::Heading, 22.),
        ] {
            s.text_styles
                .insert(style, egui::FontId::proportional(size));
        }
    });
}

pub fn panel_frame(padding: i8, left: bool) -> Frame {
    Frame::NONE
        .outer_margin(Margin {
            left: if left { 14 } else { 0 },
            right: if left { 0 } else { 14 },
            top: 14,
            bottom: 14,
        })
        .inner_margin(padding)
        .stroke(Stroke::new(1., Color32::WHITE))
        .corner_radius(20)
        .fill(Color32::from_white_alpha(227))
        .shadow(egui::epaint::Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(69, 82, 145, 16),
        })
}

pub fn center_frame() -> Frame {
    Frame::NONE.inner_margin(14)
}

pub fn header(
    ui: &mut Ui,
    art: &Artwork,
    tasks: &[&Task],
    now: DateTime<Utc>,
    can_add: bool,
) -> bool {
    if ui.ctx().content_rect().width() < 820. {
        let mut add = false;
        Frame::NONE
            .fill(PALE)
            .corner_radius(16)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.heading("学习清单");
                    ui.label(format!("共 {} 项", tasks.len()));
                    add = ui.add_enabled(can_add, primary("新增任务")).clicked();
                });
                let pending = tasks.iter().filter(|task| task.active()).count();
                caption(ui, &format!("{pending} 项待完成 · 按截止时间安排学习"));
            });
        ui.add_space(8.);
        return add;
    }
    let height = (ui.available_height() * 0.23)
        .clamp(146., 192.)
        .min(ui.available_width() * 0.32);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    art.banner(ui, area, false);
    let today = now.with_timezone(&Local);
    let weekday =
        ["一", "二", "三", "四", "五", "六", "日"][today.weekday().num_days_from_monday() as usize];
    let date = format!("{}月{}日   星期{weekday}", today.month(), today.day());
    let start = area.left_top() + vec2(21., (height - 130.) * 0.5);
    let p = ui.painter();
    p.text(
        start + vec2(0., 10.),
        Align2::LEFT_CENTER,
        date,
        FontId::proportional(13.),
        BLUE,
    );
    let title = p.text(
        start + vec2(0., 41.),
        Align2::LEFT_CENTER,
        "学习清单",
        FontId::proportional(27.),
        INK,
    );
    let total = format!("共 {} 项", tasks.len());
    let count = p.layout_no_wrap(total, FontId::proportional(13.), BLUE);
    let pos = title.right_center() + vec2(20., -count.size().y / 2.);
    p.rect_filled(
        Rect::from_min_size(pos, count.size()).expand2(vec2(9., 3.)),
        13,
        Color32::from_white_alpha(205),
    );
    p.galley(pos, count, BLUE);
    let mut pending = 0;
    let mut soon = 0;
    for task in tasks.iter().filter(|task| task.active()) {
        pending += 1;
        if TimeFilter::Next24Hours.matches(task, now, &Local) {
            soon += 1;
        }
    }
    let summary = format!("待办 {pending} 项  ·  24 小时内截止 {soon} 项");
    let width = (area.width() * 0.46).max(203.);
    let summary_rect = Rect::from_min_size(start + vec2(0., 61.), vec2(width, 24.));
    single_line(
        p,
        &summary,
        summary_rect,
        if area.width() < 530. { 13. } else { 14. },
        MUTED,
    );
    let mut actions = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_size(start + vec2(0., 95.), vec2(140., 35.))),
    );
    actions
        .add_enabled(can_add, primary("＋ 新建任务"))
        .clicked()
}

pub enum EmptyAction {
    Reset,
    Inbox,
}

pub fn empty_list(
    ui: &mut Ui,
    art: &Artwork,
    first: bool,
    report: &study_task_store::SyncInbox,
) -> Option<EmptyAction> {
    ui.vertical_centered(|ui| {
        let size = art.kitten.resolution_vec2();
        let width = (ui.available_height() * 0.48).clamp(116., 190.);
        ui.add_space(((ui.available_height() - width * size.y / size.x - 92.) * 0.4).max(0.));
        ui.add(egui::Image::from_texture(&art.kitten).fit_to_exact_size(size * (width / size.x)));
        if !first {
            ui.heading("没有符合条件的任务");
            ui.button("清除筛选")
                .clicked()
                .then_some(EmptyAction::Reset)
        } else if inbox::pending(report) > 0
            || (!report.selection.keys.is_empty() && report.latest.is_none())
        {
            ui.heading("课程同步尚未完成");
            caption(ui, "本地尚未保存任务，请查看所选课程的读取情况。");
            ui.button("查看同步收件箱")
                .clicked()
                .then_some(EmptyAction::Inbox)
        } else {
            ui.heading("记录第一项学习任务");
            caption(ui, "点击上方的「新建任务」，清单会自动保存在本机。");
            None
        }
    })
    .inner
}

pub fn empty_detail(ui: &mut Ui, art: &Artwork, first: bool, panel: &mut panel::Panel) {
    if !first {
        ui.heading("任务详情");
        caption(ui, "选择任务后，在这里查看时间、备注和提醒计划。");
        return;
    }
    let configured = !panel.inbox.selection.keys.is_empty();
    ui.heading(if configured {
        "已选 PTA 课程"
    } else {
        "从课程平台导入"
    });
    ui.vertical_centered(|ui| {
        ui.add_space(10.);
        ui.add(egui::Image::from_texture(&art.delivery).max_width(168.));
    });
    ui.add_space(12.);
    if configured {
        ui.label(format!(
            "已选 {} 门课。打开收件箱查看各门课的读取结果或重新同步。",
            panel.inbox.selection.keys.len()
        ));
        if ui
            .add_sized([ui.available_width(), 36.], primary("打开收件箱"))
            .clicked()
        {
            panel.inbox_open = true;
        }
        return;
    }
    ui.label("学习通、雨课堂、长江雨课堂、中国大学 MOOC、学堂在线、智慧树、U 校园");
    caption(ui, "本人登录后勾选课程。同步仅读取官网列表中可识别的任务。");
    if ui
        .add_sized([ui.available_width(), 36.], primary("选择课程平台"))
        .clicked()
    {
        panel.portals.open = true;
    }
    ui.add_space(10.);
    ui.strong("PTA");
    if ui
        .add_sized([ui.available_width(), 36.], egui::Button::new("登录与选课"))
        .clicked()
    {
        panel.open = true;
    }
}
fn source_tint(id: &str) -> Color32 {
    match id {
        "pta" => Color32::from_rgb(142, 138, 226),
        "chaoxing" => Color32::from_rgb(243, 151, 132),
        "mooc" => Color32::from_rgb(77, 184, 161),
        "yuketang" | "changjiang" => Color32::from_rgb(93, 161, 231),
        _ => ACCENT,
    }
}

fn single_line(p: &egui::Painter, text: &str, rect: Rect, size: f32, color: Color32) {
    let mut job = egui::text::LayoutJob::simple(
        text.into(),
        FontId::proportional(size),
        color,
        rect.width().max(1.),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let line = p.layout_job(job);
    p.galley(
        rect.left_center() - vec2(0., line.size().y * 0.5),
        line,
        color,
    );
}
