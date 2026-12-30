use super::*;
use egui::{Event, Pos2, RawInput, Rect, vec2};

// Drive the real dashboard, including the toolbar, empty list and floating window.
struct Screen {
    ctx: egui::Context,
    app: Dashboard,
}

impl Screen {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let app = Dashboard::open(&ctx, Path::new(":memory:"), true).unwrap();
        Self { ctx, app }
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1020., 645.));
        let input = RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| self.app.draw(ui));
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                let center = text.pos + text.galley.size() * 0.5;
                (screen.contains(center) && shape.clip_rect.contains(center))
                    .then(|| (text.galley.text().to_owned(), center))
            })
            .collect()
    }

    fn position(&mut self, label: &str) -> Pos2 {
        self.frame(vec![]);
        self.frame(vec![])
            .into_iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("未找到可见控件 {label}"))
            .1
    }

    fn click_at(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
    }

    fn click(&mut self, label: &str) {
        let pos = self.position(label);
        self.click_at(pos);
    }

    fn save(&mut self, name: &str) {
        self.click("筛选名称（1–24 个字符）");
        self.frame(vec![Event::Text(name.into())]);
        self.click("保存当前筛选");
    }
}

#[test]
fn compact_dashboard_saves_reopens_and_applies_the_full_filter() {
    let mut screen = Screen::new();
    let task = screen
        .app
        .tasks
        .iter_mut()
        .find(|t| t.course_name == "数据结构")
        .unwrap();
    task.deadline_utc = Some("2028-02-29T12:00:00Z".parse().unwrap());
    let expected = Filter {
        status: StatusFilter::Active,
        time: TimeFilter::Custom(
            Some("2028-02-28".parse().unwrap()),
            Some("2028-03-01".parse().unwrap()),
        ),
        platform: "pta".into(),
        course_key: task.course_key(),
        search: "  编程  数据结构 ".into(),
        sort: Sort::Updated,
    };
    screen.app.filter.clone_from(&expected);
    let button = screen.position("常用筛选");
    assert!((button.y - screen.position("批量管理").y).abs() < 2.);
    screen.click_at(button);
    screen.position("搜索内容和筛选条件仅保存在本机。");
    screen.save("  考前复习  ");
    let saved = screen.app.repo.saved_filters().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "考前复习");
    assert!(saved[0].filter == expected);
    assert!(screen.app.filter == expected);
    screen.click("关闭");
    screen.click("重置");
    assert!(screen.app.filter == Filter::default());
    screen.click("常用筛选");
    screen.position("考前复习");
    screen.position("待办 · 2028-02-28 至 2028-03-01 · 最近更新");
    screen.position("PTA · 数据结构 · 搜索「  编程  数据结构 」");
    screen.click("应用");
    assert!(screen.app.filter == expected);
    screen.position("共 1 项");
    screen.position("完成第六周编程练习");
}

#[test]
fn unavailable_course_stays_restricted_and_presets_work_from_an_empty_list() {
    let mut screen = Screen::new();
    let missing = Filter {
        platform: "pta".into(),
        course_key: format!("pta:{}", "a".repeat(64)),
        ..Default::default()
    };
    screen.app.repo.save_filter("已隐藏课程", &missing).unwrap();
    screen.click("常用筛选");
    screen.position("PTA · 已指定课程（名称不可用）");
    screen.click("应用");
    assert!(screen.app.filter == missing);
    screen.position("共 0 项");
    screen.position("所选课程不可用");
    screen.click("常用筛选");
    screen.save("保留条件");
    screen.position("保留条件");
    assert!(screen.app.filter == missing);
    assert_eq!(screen.app.repo.saved_filters().unwrap().len(), 2);
}

#[test]
fn duplicate_cancel_and_confirm_do_not_change_the_active_filter() {
    let mut screen = Screen::new();
    let original = Filter::default();
    screen.app.repo.save_filter("复习", &original).unwrap();
    let active = Filter {
        status: StatusFilter::Exact(State::Completed),
        sort: Sort::Deadline,
        time: TimeFilter::Custom(None, Some("2028-03-01".parse().unwrap())),
        ..Default::default()
    };
    screen.app.filter.clone_from(&active);
    screen.click("常用筛选");
    screen.position("已完成 · 截至 2028-03-01 · 截止时间排序");
    screen.click("保存当前筛选");
    screen.position("请输入 1–24 个字符的筛选名称");
    screen.save(" 复习 ");
    screen.position("该名称已存在，请换一个名称。");
    assert!(screen.app.filter == active);
    let saved = screen.app.repo.saved_filters().unwrap();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].filter == original);
    screen.click("删除");
    screen.position("删除「复习」？");
    screen.click("取消删除");
    let remaining = screen.app.repo.saved_filters().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].name, "复习");
    assert!(remaining[0].filter == original);
    screen.click("删除");
    screen.click("确认删除");
    assert!(screen.app.repo.saved_filters().unwrap().is_empty());
    assert!(screen.app.filter == active);
    screen.click("关闭");
    screen.click("常用筛选");
    screen.position("已保存 0/12 组");
}

#[test]
fn stale_snapshot_cannot_delete_a_replacement_with_the_same_name() {
    let mut screen = Screen::new();
    let old = Filter {
        time: TimeFilter::Today,
        ..Default::default()
    };
    let replacement = Filter {
        time: TimeFilter::Next7Days,
        ..Default::default()
    };
    screen.app.repo.save_filter("计划", &old).unwrap();
    screen.click("常用筛选");
    screen.position("计划");
    let repo = &mut screen.app.repo;
    let saved = repo.saved_filters().unwrap().pop().unwrap();
    repo.delete_filter(&saved).unwrap();
    repo.save_filter("计划", &replacement).unwrap();
    screen.click("删除");
    screen.position("全部状态 · 今天截止 · 优先级排序");
    screen.click("确认删除");
    screen.position("删除失败，记录可能已变化，请重新核对。");
    screen.position("全部状态 · 未来 7 天 · 优先级排序");
    let saved = screen.app.repo.saved_filters().unwrap();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].filter == replacement);
    assert!(screen.app.filter == Filter::default());
}

#[test]
fn invalid_lengths_are_reported_without_truncating_the_search_or_name() {
    let mut screen = Screen::new();
    screen.click("常用筛选");
    screen.save(&"名".repeat(25));
    screen.position("请输入 1–24 个字符的筛选名称");
    screen.click("关闭");
    let search = "词".repeat(201);
    screen.app.filter.search.clone_from(&search);
    screen.click("常用筛选");
    screen.save(&"名".repeat(24));
    screen.position("搜索内容超过 200 个字符，请缩短后再保存。");
    assert_eq!(screen.app.filter.search, search);
    assert!(screen.app.repo.saved_filters().unwrap().is_empty());
}

#[test]
fn full_list_scrolls_to_the_last_apply_button_at_minimum_size() {
    let mut screen = Screen::new();
    for i in 1..=12 {
        let filter = Filter {
            search: format!("练习 {i}"),
            ..Default::default()
        };
        screen
            .app
            .repo
            .save_filter(&format!("第 {i} 组"), &filter)
            .unwrap();
    }
    screen.click("常用筛选");
    screen.save("额外一组");
    screen.position("最多保存 12 组，请先删除一组。");
    screen.position("第 1 组");
    let visible = screen.frame(vec![]);
    assert!(!visible.iter().any(|(text, _)| text == "第 12 组"));
    let pos = screen.position("应用");
    screen.frame(vec![Event::PointerMoved(pos)]);
    screen.frame(vec![Event::MouseWheel {
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0., -1800.),
        modifiers: egui::Modifiers::NONE,
    }]);
    for _ in 0..12 {
        screen.frame(vec![]);
    }
    let row = screen.position("第 12 组");
    let apply = screen
        .frame(vec![])
        .into_iter()
        .find(|(text, center)| text == "应用" && (center.y - row.y).abs() < 12.)
        .expect("最后一组的应用按钮必须可见");
    screen.click_at(apply.1);
    assert_eq!(screen.app.filter.search, "练习 12");
    assert_eq!(screen.app.repo.saved_filters().unwrap().len(), 12);
}
