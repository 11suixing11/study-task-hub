use super::*;
use egui::{Event, PointerButton, Pos2, RawInput, Rect, Vec2, vec2};

fn render(
    app: &mut Dashboard,
    ctx: &egui::Context,
    size: Vec2,
    events: Vec<Event>,
) -> Vec<(String, Pos2)> {
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |ui| app.draw(ui),
    );
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some((
                text.galley.text().to_owned(),
                text.pos + text.galley.size() / 2.,
            )),
            _ => None,
        })
        .collect()
}

fn tap(app: &mut Dashboard, ctx: &egui::Context, size: Vec2, label: &str) {
    render(app, ctx, size, vec![]);
    let text = render(app, ctx, size, vec![]);
    let position = text
        .iter()
        .find(|(s, _)| s == label)
        .unwrap_or_else(|| panic!("missing {label}"))
        .1;
    assert!(
        Rect::from_min_size(Pos2::ZERO, size).contains(position),
        "{label} offscreen"
    );
    let button = |pressed| Event::PointerButton {
        pos: position,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    render(
        app,
        ctx,
        size,
        vec![Event::PointerMoved(position), button(true)],
    );
    render(app, ctx, size, vec![button(false)]);
    render(app, ctx, size, vec![]);
}

#[test]
fn phone_tabs_keep_actions_visible_without_three_columns() {
    for width in [360., 390., 600.] {
        let ctx = egui::Context::default();
        let mut app = Dashboard::open(&ctx, Path::new(":memory:"), true).unwrap();
        let size = vec2(width, 800.);
        render(&mut app, &ctx, size, vec![]);
        let labels = render(&mut app, &ctx, size, vec![]);
        for name in ["任务", "平台与筛选", "任务详情", "新增任务"] {
            assert!(
                labels.iter().any(|(text, point)| text == name
                    && Rect::from_min_size(Pos2::ZERO, size).contains(*point)),
                "{width}: {name}"
            );
        }
        assert!(!labels.iter().any(|(text, _)| text == "标记完成"));
        tap(&mut app, &ctx, size, "任务详情");
        let labels = render(&mut app, &ctx, size, vec![]);
        assert!(labels.iter().any(|(text, point)| text == "标记完成"
            && Rect::from_min_size(Pos2::ZERO, size).contains(*point)));
        tap(&mut app, &ctx, size, "平台与筛选");
        assert!(
            !render(&mut app, &ctx, size, vec![])
                .iter()
                .any(|(text, _)| text == "标记完成")
        );
        tap(&mut app, &ctx, size, "任务");
        assert!(
            render(&mut app, &ctx, size, vec![])
                .iter()
                .any(|(text, _)| text == "学习清单")
        );
    }
}

#[test]
fn phone_task_completion_persists_when_returning_to_list() {
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, Path::new(":memory:"), true).unwrap();
    let size = vec2(390., 800.);
    render(&mut app, &ctx, size, vec![]);
    let task = app
        .tasks
        .iter()
        .find(|task| task.id == app.selected)
        .unwrap()
        .clone();
    assert!(task.active());
    tap(&mut app, &ctx, size, "任务详情");
    tap(&mut app, &ctx, size, "标记完成");
    assert_eq!(
        app.repo
            .list()
            .unwrap()
            .iter()
            .find(|item| item.id == task.id)
            .unwrap()
            .state,
        State::Completed
    );
    tap(&mut app, &ctx, size, "任务");
    assert!(
        app.tasks
            .iter()
            .any(|item| item.id == task.id && item.state == State::Completed)
    );
    render(&mut app, &ctx, vec2(1210., 760.), vec![]);
    assert!(
        app.tasks
            .iter()
            .any(|item| item.id == task.id && item.state == State::Completed)
    );
}

#[test]
fn phone_new_task_can_be_cancelled_without_writing() {
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, Path::new(":memory:"), true).unwrap();
    let size = vec2(360., 800.);
    let before = app.repo.list().unwrap();
    tap(&mut app, &ctx, size, "新增任务");
    assert!(app.editor.is_some());
    tap(&mut app, &ctx, size, "取消");
    assert!(app.editor.is_none());
    assert!(app.repo.list().unwrap() == before);
}

#[test]
fn phone_assistant_keeps_opening_controls_inside_the_screen() {
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, Path::new(":memory:"), true).unwrap();
    let task = app.tasks[0].clone();
    app.study.select(&mut app.repo, &task);
    let size = vec2(360., 800.);
    for _ in 0..3 {
        render(&mut app, &ctx, size, vec![]);
    }
    let labels = render(&mut app, &ctx, size, vec![]);
    for label in ["学习助手", "打开官网", "离线试用"] {
        assert!(
            labels.iter().any(|(text, point)| text == label
                && Rect::from_min_size(Pos2::ZERO, size).contains(*point)),
            "{label}"
        );
    }
}
