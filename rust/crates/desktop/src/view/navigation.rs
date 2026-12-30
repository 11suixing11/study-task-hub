//! Task views, platform navigation, search and list filters.
mod dates;
#[cfg(test)]
mod tests;

use super::*;

fn unfiltered(f: &Filter) -> bool {
    f.status == StatusFilter::All
        && f.time == TimeFilter::All
        && f.platform.is_empty()
        && f.course_key.is_empty()
        && f.search.trim().is_empty()
}

enum Symbol<'a> {
    List,
    Clock,
    Done,
    Mail,
    Grid,
    Source(&'a str),
}

fn nav(ui: &mut Ui, icon: Symbol<'_>, label: &str, n: usize, on: bool) -> bool {
    let height = ui.spacing().interact_size.y;
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if on || response.hovered() {
        ui.painter()
            .rect_filled(r, 11, if on { PALE } else { PAPER });
    }
    let color = if on { BLUE } else { INK };
    let p = ui.painter();
    let c = r.left_center() + vec2(16., 0.);
    let stroke = Stroke::new(1.5, if on { BLUE } else { MUTED });
    match icon {
        Symbol::List => {
            for y in [-5., 0., 5.] {
                p.circle_filled(c + vec2(-6., y), 1.2, stroke.color);
                p.line_segment([c + vec2(-2., y), c + vec2(7., y)], stroke);
            }
        }
        Symbol::Clock | Symbol::Done => {
            p.circle_stroke(c, 7., stroke);
            let path = if matches!(icon, Symbol::Clock) {
                vec![c + vec2(0., -4.), c, c + vec2(3., 2.)]
            } else {
                vec![c + vec2(-3.5, 0.), c + vec2(-1., 2.5), c + vec2(3.5, -2.5)]
            };
            p.line(path, stroke);
        }
        Symbol::Mail => {
            let envelope = Rect::from_center_size(c, vec2(15., 12.));
            p.rect_stroke(envelope, 3, stroke, egui::StrokeKind::Middle);
            p.line(
                vec![
                    envelope.left_top() + vec2(1., 2.),
                    c + vec2(0., 1.),
                    envelope.right_top() + vec2(-1., 2.),
                ],
                stroke,
            );
        }
        Symbol::Grid => {
            for x in [-4., 4.] {
                for y in [-4., 4.] {
                    p.rect_stroke(
                        Rect::from_center_size(c + vec2(x, y), vec2(5., 5.)),
                        1,
                        stroke,
                        egui::StrokeKind::Middle,
                    );
                }
            }
        }
        Symbol::Source(id) => {
            p.circle_filled(c, 4.5, source_tint(id));
        }
    }
    let number = p.layout_no_wrap(n.to_string(), FontId::proportional(13.), stroke.color);
    let badge = Rect::from_min_size(
        r.right_center() - vec2(number.size().x.max(9.) + 21., 10.),
        vec2(number.size().x.max(9.) + 14., 20.),
    );
    p.rect_filled(badge, 10, if on { Color32::WHITE } else { PAPER });
    p.galley(badge.center() - number.size() / 2., number, stroke.color);
    let space = Rect::from_min_max(
        r.min + vec2(31., 0.),
        egui::pos2(badge.left() - 3., r.bottom()),
    );
    single_line(p, label, space, 14., color);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
pub fn sidebar(
    ui: &mut Ui,
    f: &mut Filter,
    tasks: &[Task],
    demo: bool,
    notify: &mut bool,
    panel: &mut panel::Panel,
    icon: &egui::TextureHandle,
) -> bool {
    let mut refresh = false;
    egui::ScrollArea::vertical().show(ui, |ui| {
        let compact = ui.available_height() < 680.;
        ui.spacing_mut().interact_size.y = if compact { 30. } else { 34. };
        ui.spacing_mut().item_spacing.y = if compact { 4. } else { 7. };
        ui.add_space(3.);
        ui.horizontal(|ui| {
            ui.add(egui::Image::from_texture(icon).fit_to_exact_size(vec2(39., 39.)));
            ui.label(RichText::new("学习任务中心").strong().size(17.));
        });
        ui.add_space(if compact { 5. } else { 10. });
        caption(ui, "任务视图");
        if nav(
            ui,
            Symbol::List,
            "全部任务",
            tasks.len(),
            !panel.inbox_open && unfiltered(f),
        ) {
            panel.inbox_open = false;
            *f = Filter::default();
            dates::discard(ui);
        }
        if nav(
            ui,
            Symbol::Clock,
            "待办",
            tasks.iter().filter(|t| t.active()).count(),
            !panel.inbox_open && f.status == StatusFilter::Active,
        ) {
            panel.inbox_open = false;
            f.status = StatusFilter::Active;
        }
        if nav(
            ui,
            Symbol::Done,
            "已完成",
            tasks.iter().filter(|t| t.state == State::Completed).count(),
            !panel.inbox_open && f.status == StatusFilter::Exact(State::Completed),
        ) {
            panel.inbox_open = false;
            f.status = StatusFilter::Exact(State::Completed);
        }
        if nav(
            ui,
            Symbol::Mail,
            "同步收件箱",
            inbox::pending(&panel.inbox),
            panel.inbox_open,
        ) {
            panel.inbox_open = true;
        }
        ui.add_space(6.);
        ui.separator();
        if !demo {
            if ui.add_sized([ui.available_width(), 34.], primary("平台管理")).clicked() {
                panel.portals.open = true;
            }
            if ui.add_sized([ui.available_width(), 30.], egui::Button::new("PTA 登录与同步")).clicked() {
                panel.open = true;
            }
            ui.add_space(3.);
        }
        caption(ui, "任务来源");
        if nav(
            ui,
            Symbol::Grid,
            "全部平台",
            tasks.len(),
            !panel.inbox_open && f.platform.is_empty() && f.course_key.is_empty(),
        ) {
            panel.inbox_open = false;
            f.platform.clear();
            f.course_key.clear();
        }
        for &(id, name) in PLATFORMS {
            let n = tasks.iter().filter(|t| t.platform_id == id).count();
            if n > 0
                && nav(
                    ui,
                    Symbol::Source(id),
                    name,
                    n,
                    !panel.inbox_open && f.platform == id,
                )
            {
                panel.inbox_open = false;
                f.platform = id.into();
                f.course_key.clear();
            }
        }
        ui.add_space(if compact { 4. } else { 12. });
        ui.separator();
        ui.colored_label(
            BLUE,
            if demo {
                "演示模式 · 关闭后重置"
            } else {
                "开发预览 · 仅本机保存"
            },
        );
        let button_size = [ui.available_width(), 30.];
        if demo {
            if ui
                .add_sized(button_size, egui::Button::new("模拟 PTA 同步"))
                .clicked()
            {
                panel.simulation = Some(demo::Scenario::Full);
            }
            if ui
                .add_sized(button_size, egui::Button::new("模拟部分失败"))
                .clicked()
            {
                panel.simulation = Some(demo::Scenario::Partial);
                panel.inbox_open = true;
            }
            caption(ui, "离线示例 · 不发送通知");
        } else {
            caption(ui, &panel.status);
            ui.checkbox(notify, "系统通知").on_hover_text(
                "仅在应用运行时发送，通知可能显示任务标题。\n可在「安静时段」中勾选「隐藏任务标题」。",
            );
        }
        refresh = ui
            .add_sized(button_size, egui::Button::new("刷新清单"))
            .clicked();
    });
    refresh
}

const SEARCH_HINT: &str = "跨平台、课程、标题、成绩和备注搜索，多词用空格分隔  Ctrl+F";

fn search_box(ui: &mut Ui, query: &mut String) {
    let id = egui::Id::unique("task_list_search");
    // Leave shortcuts with the active editor, popup or modal, even before a modal field has focus.
    if ui.is_enabled()
        && ui.memory(|m| m.top_modal_layer().is_none() && m.focused().is_none_or(|f| f == id))
        && !egui::Popup::is_any_open(ui.ctx())
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::F))
    {
        ui.memory_mut(|memory| memory.request_focus(id));
    }

    let can_clear = !query.is_empty();
    let search = ui.add(
        egui::TextEdit::singleline(query)
            .id(id)
            .hint_text(RichText::new(SEARCH_HINT).size(13.))
            .desired_width(f32::INFINITY)
            .margin(Margin {
                left: 37,
                right: if can_clear { 90 } else { 12 },
                top: 9,
                bottom: 9,
            }),
    );
    let lens = search.rect.left_center() + vec2(18., -1.);
    let pen = Stroke::new(1.6, MUTED);
    ui.painter().circle_stroke(lens, 5.5, pen);
    ui.painter()
        .line_segment([lens + vec2(4., 4.), lens + vec2(8., 8.)], pen);
    if can_clear {
        // The reserved right margin keeps the button clear of long, horizontally scrolled queries.
        let clear =
            Rect::from_center_size(search.rect.right_center() - vec2(44., 0.), vec2(80., 30.));
        if ui.place(clear, egui::Button::new("清空搜索")).clicked() {
            query.clear();
            search.request_focus();
        }
        search.on_hover_text(SEARCH_HINT);
    }
}

pub fn toolbar(ui: &mut Ui, f: &mut Filter, tasks: &[Task]) {
    let mut draft = dates::take(ui, f);
    search_box(ui, &mut f.search);
    ui.horizontal_wrapped(|ui| {
        let width = ui.available_width();
        ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::from_white_alpha(220);
        dates::menu(ui, &mut f.time, &mut draft);
        let mut courses = std::collections::BTreeMap::new();
        for task in tasks
            .iter()
            .filter(|t| f.platform.is_empty() || f.platform == t.platform_id)
        {
            let name = if task.course_name.is_empty() {
                "未填写课程"
            } else {
                &task.course_name
            };
            courses
                .entry(task.course_key())
                .or_insert_with(|| format!("{} · {}", name, platform_name(&task.platform_id)));
        }
        egui::ComboBox::from_id_salt("course")
            .width((width - 323.).clamp(124., 280.))
            .truncate()
            .selected_text(if f.course_key.is_empty() {
                "全部课程"
            } else {
                courses
                    .get(&f.course_key)
                    .map_or("所选课程不可用", String::as_str)
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut f.course_key, String::new(), "全部课程");
                ui.set_max_width(320.);
                for (key, label) in courses {
                    ui.selectable_value(&mut f.course_key, key, label);
                }
            });
        let sorts = [
            (Sort::Priority, "优先级排序"),
            (Sort::Deadline, "截止时间排序"),
            (Sort::Updated, "最近更新"),
        ];
        egui::ComboBox::from_id_salt("sort")
            .width(134.)
            .selected_text(sorts.iter().find(|x| x.0 == f.sort).unwrap().1)
            .show_ui(ui, |ui| {
                for (v, s) in sorts {
                    ui.selectable_value(&mut f.sort, v, s);
                }
            });
        if ui.button("重置").clicked() {
            *f = Filter::default();
            draft = None;
        }
    });
    dates::details(ui, f, draft);
}
