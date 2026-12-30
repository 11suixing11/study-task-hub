use super::*;
use chrono::FixedOffset;
use dates::parse_range;
use egui::{Event, Pos2, RawInput};

#[test]
fn custom_dates_require_real_ordered_calendar_days() {
    for (start, end) in [
        (" ", ""),
        ("2028-2-09", ""),
        ("", "2028/02/29"),
        ("0000-01-01", ""),
        ("2027-02-29", ""),
        ("2028-02-29", "2028-02-30"),
        ("2028-03-01", "2028-02-29"),
        ("2028-02-29 00:00", ""),
    ] {
        assert!(parse_range(start, end).is_err(), "{start} / {end}");
    }
    let leap_day = Some("2028-02-29".parse().unwrap());
    assert!(parse_range(" 2028-02-29 ", " ") == Ok(TimeFilter::Custom(leap_day, None)));
    assert!(parse_range("", "2028-02-29") == Ok(TimeFilter::Custom(None, leap_day)));
}

#[test]
fn custom_dates_include_local_midnight_and_the_entire_end_day() {
    let zone = FixedOffset::east_opt(8 * 3600).unwrap();
    let now = "2028-03-02T00:00:00Z".parse().unwrap();
    let tasks = [
        ("前一天", Some("2028-02-28T15:59:59.999Z")),
        ("零点", Some("2028-02-28T16:00:00Z")),
        ("日末", Some("2028-02-29T15:59:59.999Z")),
        ("次日", Some("2028-02-29T16:00:00Z")),
        ("未知", None),
    ]
    .map(|(title, deadline)| {
        Task::manual(
            Draft {
                title: title.into(),
                platform_id: "pta".into(),
                deadline_utc: deadline.map(|d| d.parse().unwrap()),
                deadline_kind: if deadline.is_some() {
                    DeadlineKind::Known
                } else {
                    DeadlineKind::Unknown
                },
                ..Default::default()
            },
            now,
        )
        .unwrap()
    });
    for (start, end, expected) in [
        ("2028-02-29", "", vec!["零点", "日末", "次日"]),
        ("", "2028-02-29", vec!["前一天", "零点", "日末"]),
        ("2028-02-29", "2028-02-29", vec!["零点", "日末"]),
    ] {
        let filter = Filter {
            time: parse_range(start, end).unwrap(),
            sort: Sort::Deadline,
            ..Default::default()
        };
        let titles: Vec<_> = filter
            .apply(&tasks, now, &zone)
            .into_iter()
            .map(|task| task.title.as_str())
            .collect();
        assert_eq!(titles, expected);
    }
}

// Exercise the real three-column layout, including the popup, at the minimum window size.
struct Window {
    ctx: egui::Context,
    app: Dashboard,
}

impl Window {
    fn new() -> Self {
        Self::open(true)
    }

    fn open(demo: bool) -> Self {
        let ctx = egui::Context::default();
        let app = Dashboard::open(&ctx, Path::new(":memory:"), demo).unwrap();
        Self { ctx, app }
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Rect)> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1020., 645.))),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| self.app.draw(ui));
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if !t.galley.text().is_empty() => Some((
                    t.galley.text().to_owned(),
                    Rect::from_min_size(t.pos, t.galley.size()),
                )),
                _ => None,
            })
            .collect()
    }

    fn rect(&mut self, label: &str) -> Rect {
        self.frame(vec![]);
        self.frame(vec![])
            .into_iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("未找到控件 {label}"))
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
        let pos = self.rect(label).center();
        self.click_at(pos);
    }

    fn ctrl_f(&mut self) {
        let key = |pressed| Event::Key {
            key: egui::Key::F,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers {
                ctrl: true,
                command: true,
                ..egui::Modifiers::NONE
            },
        };
        self.frame(vec![key(true), key(false)]);
    }

    fn edit_dates(&mut self, selected: &str) {
        self.click(selected);
        self.click("自定义日期…");
    }

    fn type_date(&mut self, label: &str, value: &str) {
        let pos = self.rect(label).right_center() + vec2(24., 0.);
        self.click_at(pos);
        self.frame(vec![Event::Text(value.into())]);
    }

    fn assert_closed(&mut self) {
        assert!(!self.frame(vec![]).iter().any(|(s, _)| s == "应用"));
    }
}

#[test]
fn compact_custom_date_clicks_preserve_other_filters_and_clear_only_dates() {
    let mut window = Window::new();
    // Keep the demo task inside the interval regardless of the host's local offset.
    let exercise = window
        .app
        .tasks
        .iter_mut()
        .find(|task| task.course_name == "数据结构")
        .unwrap();
    exercise.deadline_utc = Some("2028-02-29T12:00:00Z".parse().unwrap());
    window.click("PTA");
    window.click("待办");
    window.click("全部课程");
    window.click("数据结构 · PTA");
    window.click(SEARCH_HINT);
    window.frame(vec![Event::Text("编程".into())]);
    let course = window.app.filter.course_key.clone();
    assert!(!course.is_empty());
    window.edit_dates("全部时间");
    window.type_date("起始", "2028-02-28");
    window.type_date("结束", "2028-03-01");
    assert!(window.app.filter.time == TimeFilter::All);
    window.click("应用");
    window.assert_closed();
    let range = parse_range("2028-02-28", "2028-03-01").unwrap();
    assert!(window.app.filter.time == range);
    window.rect("共 1 项");
    window.rect("完成第六周编程练习");
    window.edit_dates("自定义日期");
    for label in [
        "已生效：2028-02-28 至 2028-03-01（含首尾）",
        "清除日期",
        "2028-02-28",
        "2028-03-01",
        "应用",
        "取消",
        "重置",
    ] {
        let rect = window.rect(label);
        assert!(
            rect.left() >= 218. && rect.right() <= 710.,
            "{label} {rect:?}"
        );
        assert!(
            rect.top() >= 0. && rect.bottom() <= 645.,
            "{label} {rect:?}"
        );
    }
    window.click("取消");
    window.assert_closed();
    assert!(window.app.filter.time == range);
    window.click("清除日期");
    let f = &window.app.filter;
    assert!(f.time == TimeFilter::All && f.status == StatusFilter::Active);
    assert_eq!(f.search, "编程");
    assert_eq!(f.platform, "pta");
    assert_eq!(f.course_key, course);
    assert_eq!(f.apply(&window.app.tasks, Utc::now(), &Local).len(), 1);
}

#[test]
fn invalid_or_cancelled_dates_never_replace_the_applied_range() {
    let mut window = Window::new();
    window.click("全部时间");
    window.click("今天截止");
    window.edit_dates("今天截止");
    window.click("应用");
    window.rect("请至少填写一个日期");
    window.type_date("起始", "2028-02-30");
    window.click("应用");
    window.rect("起始日期无效，请按 YYYY-MM-DD 填写");
    assert!(window.app.filter.time == TimeFilter::Today);
    window.click("取消");
    window.edit_dates("今天截止");
    window.type_date("起始", "2028-02-29");
    window.click("应用");
    let from = parse_range("2028-02-29", "").unwrap();
    assert!(window.app.filter.time == from);
    window.edit_dates("自定义日期");
    window.type_date("结束", "2028-02-28");
    window.click("应用");
    window.rect("起始日期不能晚于结束日期");
    window.rect("已生效：2028-02-29 起（含当天）");
    assert!(window.app.filter.time == from);
    window.click("取消");
    window.assert_closed();
    assert!(window.app.filter.time == from);
    window.click("清除日期");
    window.edit_dates("全部时间");
    window.type_date("结束", "2028-02-29");
    window.click("应用");
    window.rect("已生效：截至 2028-02-29（含当天）");
    assert!(window.app.filter.time == parse_range("", "2028-02-29").unwrap());
}

#[test]
fn date_drafts_close_on_preset_sidebar_toolbar_and_empty_list_resets() {
    let mut window = Window::new();
    window.edit_dates("全部时间");
    window.type_date("起始", "2028-02-29");
    window.click("全部时间");
    window.click("未来 7 天");
    window.assert_closed();
    assert!(window.app.filter.time == TimeFilter::Next7Days);
    window.click("PTA");
    window.edit_dates("未来 7 天");
    window.click("重置");
    window.assert_closed();
    assert!(unfiltered(&window.app.filter));
    window.edit_dates("全部时间");
    window.click("全部任务");
    window.assert_closed();
    window.app.filter.search = "不会匹配的搜索词".into();
    window.edit_dates("全部时间");
    window.click("清除筛选");
    window.assert_closed();
    assert!(unfiltered(&window.app.filter));
}

#[test]
fn all_tasks_highlight_requires_an_unrestricted_list() {
    let mut filter = Filter {
        sort: Sort::Updated,
        search: "  ".into(),
        ..Default::default()
    };
    assert!(unfiltered(&filter));
    filter.search = "编程".into();
    assert!(!unfiltered(&filter));
    filter.search.clear();
    filter.platform = "pta".into();
    assert!(!unfiltered(&filter));
    filter.platform.clear();
    filter.course_key = "course".into();
    assert!(!unfiltered(&filter));
    filter.course_key.clear();
    filter.status = StatusFilter::Active;
    assert!(!unfiltered(&filter));
    filter.status = StatusFilter::All;
    filter.time = parse_range("2028-02-29", "").unwrap();
    assert!(!unfiltered(&filter));
}

#[test]
fn compact_ctrl_f_searches_across_fields_and_clears_only_the_query() {
    let mut window = Window::new();
    let task = window
        .app
        .tasks
        .iter_mut()
        .find(|task| task.course_name == "数据结构")
        .unwrap();
    task.score_text = "95/100".into();
    let filters = Filter {
        platform: task.platform_id.clone(),
        course_key: task.course_key(),
        status: StatusFilter::Active,
        time: TimeFilter::Next7Days,
        sort: Sort::Deadline,
        ..Default::default()
    };
    window.app.filter.clone_from(&filters);
    let hint = window.rect(SEARCH_HINT);
    assert!(hint.left() >= 218. && hint.right() <= 710.);
    let reset = window.rect("重置");
    let batch = window.rect("批量管理");
    window.ctrl_f();
    let query = "pta 数据结构 编程 95/100 栈";
    window.frame(vec![Event::Text(query.into())]);
    assert_eq!(window.app.filter.search, query);
    window.rect("共 1 项");
    let clear = window.rect("清空搜索");
    assert!(clear.left() > hint.left() && clear.right() <= 710.);
    assert!((clear.center().y - hint.center().y).abs() < 4.);
    assert!((window.rect("重置").top() - reset.top()).abs() < 1.);
    assert!((window.rect("批量管理").top() - batch.top()).abs() < 1.);
    window.frame(vec![Event::Text(" 不存在".into())]);
    window.rect("共 0 项");
    window.click("清空搜索");
    assert!(window.app.filter == filters);
    window.rect(SEARCH_HINT);
    window.rect("共 1 项");
}

#[test]
fn compact_ctrl_f_respects_modal_and_editor_input() {
    let mut window = Window::open(false);
    window.click("安静时段");
    window.rect("启用安静时段");
    window.ctrl_f();
    window.frame(vec![Event::Text("不能写入后台".into())]);
    assert!(window.app.filter.search.is_empty());
    window.click("取消");
    window.click("＋ 新建任务");
    window.click("如 A+ 或 85/100");
    window.ctrl_f();
    window.frame(vec![Event::Text("91".into())]);
    let editor = window.app.editor.as_ref().unwrap();
    assert_eq!(editor.fields.score_text, "91");
    assert!(window.app.filter.search.is_empty());
}

#[test]
fn applying_saved_dates_discards_an_unsubmitted_custom_range() {
    let mut window = Window::new();
    let restored = Filter {
        time: parse_range("", "2029-06-30").unwrap(),
        search: "PTA 编程".into(),
        ..Default::default()
    };
    window.app.repo.save_filter("期末任务", &restored).unwrap();
    window.app.filter.time = parse_range("2028-02-29", "").unwrap();
    window.edit_dates("自定义日期");
    window.type_date("结束", "2028-03-");
    window.ctrl_f();
    window.frame(vec![Event::Text("10".into())]);
    window.rect("2028-03-10");
    assert!(window.app.filter.search.is_empty());
    let inline_apply = window.rect("应用");
    window.click("常用筛选");
    window.rect("期末任务");
    window.click("筛选名称（1–24 个字符）");
    window.ctrl_f();
    window.frame(vec![Event::Text("未保存的名称".into())]);
    window.rect("未保存的名称");
    assert!(window.app.filter.search.is_empty());
    // The saved-filter window and the inline date editor both have an Apply button.
    let saved_apply = window
        .frame(vec![])
        .into_iter()
        .find(|(text, rect)| text == "应用" && *rect != inline_apply)
        .expect("常用筛选的应用按钮")
        .1;
    window.click_at(saved_apply.center());
    window.rect("已生效：截至 2029-06-30（含当天）");
    window.assert_closed();
    assert!(window.app.filter == restored);
    window.edit_dates("自定义日期");
    window.rect("2029-06-30");
    window.click("应用");
    assert!(window.app.filter == restored);
}
