use super::{Action, Model};
use crate::{BLUE, RED, caption, primary};
use eframe::egui::{self, Ui};
use study_task_domain::platform_name;
use study_task_store::PORTALS;

pub(super) fn show(ctx: &egui::Context, model: &mut Model, open: &mut bool) -> Option<Action> {
    let screen = ctx.content_rect();
    let mut action = None;
    egui::Window::new("平台管理")
        .open(open)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .frame(
            egui::Frame::window(&ctx.global_style())
                .fill(egui::Color32::WHITE)
                .inner_margin(18)
                .corner_radius(18),
        )
        .default_width(516.)
        .min_width((screen.width() - 40.).clamp(180., 380.))
        .max_width((screen.width() - 40.).max(180.))
        .default_height(360.)
        .max_height((screen.height() - 80.).max(80.))
        .vscroll(true)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 9.;
            action = controls(ui, model);
        });
    if !*open {
        model.confirm = false;
        return None;
    }
    action
}

fn controls(ui: &mut Ui, model: &mut Model) -> Option<Action> {
    let platform = platform_name(&model.id);
    if model.busy {
        model.confirm = false;
        ui.strong(platform);
        let stop = ui.horizontal_wrapped(|ui| {
            ui.spinner();
            ui.button("停止").clicked()
        });
        ui.colored_label(BLUE, &model.status);
        return stop.inner.then_some(Action::Stop);
    }
    if model.confirm {
        ui.label(format!("清除「{platform}」的同步登录和选课？"));
        caption(ui, "将关闭自动同步，保留已保存的任务和学习助手登录。");
        return ui
            .horizontal_wrapped(|ui| {
                if ui.button("取消").clicked() {
                    model.confirm = false;
                }
                if ui
                    .button(egui::RichText::new("确认清除").color(RED))
                    .clicked()
                {
                    model.confirm = false;
                    return Some(Action::Clear);
                }
                None
            })
            .inner;
    }

    let mut selected = model.id.as_str();
    for group in PORTALS.chunks(4) {
        ui.horizontal_wrapped(|ui| {
            for &id in group {
                let active = selected == id;
                let item =
                    egui::Button::new(egui::RichText::new(platform_name(id)).color(if active {
                        egui::Color32::WHITE
                    } else {
                        crate::INK
                    }))
                    .min_size(egui::vec2(95., 32.))
                    .fill(if active { BLUE } else { crate::PALE })
                    .corner_radius(12);
                if ui.add(item).clicked() {
                    selected = id;
                }
            }
        });
    }
    if selected != model.id.as_str() {
        return Some(Action::Switch(selected.to_owned()));
    }

    ui.separator();
    ui.strong(format!("{platform} · 课程与同步"));
    caption(
        ui,
        "请本人登录官网，登录完成后关闭窗口。勾选课程并保存，即可读取任务。",
    );
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if ui.add(primary("官网登录")).clicked() {
            action = Some(Action::Login);
        }
        if ui.button("刷新课程").clicked() {
            action = Some(Action::Catalog);
        }
        if ui.button("清除登录").clicked() {
            model.confirm = true;
        }
    });
    ui.colored_label(BLUE, &model.status);
    ui.separator();
    if !model.loaded {
        if model.automatic && ui.button("关闭自动同步").clicked() {
            return Some(Action::Pause);
        }
        if model.names.is_empty() && model.checks.is_empty() {
            caption(
                ui,
                "首次使用请先登录。已有登录状态时，点「刷新课程」即可重新读取目录。",
            );
            return action;
        }
        caption(ui, "刷新课程后可修改选课和定时设置。");
    }
    ui.add_enabled_ui(model.loaded, |ui| {
        courses(ui, model);
        ui.checkbox(&mut model.automatic, "运行期间每 30 分钟自动同步");
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(model.loaded, primary("保存并同步"))
            .clicked()
        {
            action = Some(Action::Save);
        }
        if ui
            .add_enabled(!model.checks.is_empty(), egui::Button::new("立即同步"))
            .clicked()
        {
            action = Some(Action::Sync);
        }
    });
    caption(ui, "立即同步只使用已保存的选课。");
    action
}

fn courses(ui: &mut Ui, model: &mut Model) {
    if model.names.is_empty() {
        if model.loaded {
            caption(ui, "当前目录没有课程。");
        }
        return;
    }
    let search = ui.add(
        egui::TextEdit::singleline(&mut model.search)
            .id_salt(("portal_search", &model.id))
            .hint_text("搜索课程名称")
            .desired_width(ui.available_width()),
    );
    let query = model.search.trim().to_lowercase();
    let mut matches: Vec<_> = model
        .names
        .iter()
        .filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query))
        .map(|(key, name)| (name, key))
        .collect();
    matches.sort_unstable();
    caption(
        ui,
        &format!(
            "已选 {} 门 · 匹配 {}/{} 门",
            model.checks.len(),
            matches.len(),
            model.names.len()
        ),
    );
    if matches.is_empty() {
        caption(ui, "没有匹配的课程，请修改搜索词。");
        return;
    }
    let mut list = egui::ScrollArea::vertical()
        .id_salt(("portal_courses", &model.id))
        .auto_shrink([false, true])
        .max_height(185.);
    if search.changed() {
        list = list.vertical_scroll_offset(0.);
    }
    list.show(ui, |ui| {
        for (name, key) in matches {
            ui.push_id(key, |ui| {
                let mut checked = model.checks.contains(key);
                if ui.checkbox(&mut checked, name.as_str()).changed() {
                    if checked {
                        model.checks.insert(key.clone());
                    } else {
                        model.checks.remove(key);
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Pos2, RawInput, Rect, vec2};

    fn model() -> Model {
        Model {
            id: "yuketang".into(),
            names: [
                ("a".repeat(64), "Rust 入门".into()),
                ("b".repeat(64), "大学物理".into()),
            ]
            .into(),
            checks: ["b".repeat(64)].into(),
            automatic: false,
            search: "  rUsT 入  ".into(),
            status: String::new(),
            busy: false,
            confirm: false,
            loaded: false,
        }
    }

    fn click(model: &mut Model, label: &str) -> Option<Action> {
        let ctx = egui::Context::default();
        let mut action = None;
        let mut frame = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 700.))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                if let Some(clicked) = controls(ui, model) {
                    action = Some(clicked);
                }
            });
            output.textures_delta.clear();
            output.shapes.iter().find_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                let pos = text.pos + text.galley.size() * 0.5;
                (text.galley.text() == label && shape.clip_rect.contains(pos)).then_some(pos)
            })
        };
        frame(vec![]);
        let pos = frame(vec![]).expect("控件应可见");
        frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        action
    }

    #[test]
    fn only_a_complete_catalog_allows_editing_and_saving() {
        let mut m = model();
        let saved = m.checks.clone();
        assert!(click(&mut m, "Rust 入门").is_none());
        assert_eq!(m.checks, saved);
        assert!(click(&mut m, "运行期间每 30 分钟自动同步").is_none());
        assert!(!m.automatic);
        assert!(click(&mut m, "保存并同步").is_none());
        assert!(matches!(click(&mut m, "立即同步"), Some(Action::Sync)));

        m.loaded = true;
        assert!(click(&mut m, "已选 1 门 · 匹配 1/2 门").is_none());
        assert!(click(&mut m, "Rust 入门").is_none());
        assert_eq!(m.checks.len(), 2);
        assert!(click(&mut m, "运行期间每 30 分钟自动同步").is_none());
        assert!(m.automatic);
        assert!(matches!(click(&mut m, "保存并同步"), Some(Action::Save)));
        assert!(click(&mut m, "Rust 入门").is_none());
        assert_eq!(m.checks, saved);
    }

    #[test]
    fn switching_is_deferred_and_clear_requires_confirmation() {
        let mut m = model();
        assert!(matches!(click(&mut m, "官网登录"), Some(Action::Login)));
        assert!(matches!(click(&mut m, "刷新课程"), Some(Action::Catalog)));
        assert!(matches!(
            click(&mut m, platform_name("changjiang")),
            Some(Action::Switch(id)) if id == "changjiang"
        ));
        assert_eq!(m.id, "yuketang");
        assert!(click(&mut m, "清除登录").is_none());
        assert!(click(&mut m, "取消").is_none());
        assert!(!m.confirm);
        assert!(click(&mut m, "清除登录").is_none());
        assert!(matches!(click(&mut m, "确认清除"), Some(Action::Clear)));
        assert!(!m.confirm);

        m.confirm = true;
        m.busy = true;
        assert!(matches!(click(&mut m, "停止"), Some(Action::Stop)));
        assert!(!m.confirm);
    }
}
