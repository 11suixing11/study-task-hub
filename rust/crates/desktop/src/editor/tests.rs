use super::*;
use egui::{Event, Pos2, RawInput, Rect, vec2};

fn synced_task() -> Task {
    let mut task = Task::manual(
        Draft {
            title: "随堂练习".into(),
            platform_id: "pta".into(),
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some("2027-01-02T10:11:12.1234567+08:00".parse().unwrap()),
            progress_percent: Some(31.234_567_890_123),
            score_text: "83.00 / 90".into(),
            ..Default::default()
        },
        Utc::now(),
    )
    .unwrap();
    task.source = Source::Pta;
    task.deadline_evidence = Evidence::InferredYear;
    task
}

#[test]
fn progress_is_optional_bounded_and_independent_of_score() {
    let mut editor = Editor::new(None, "pta");
    editor.fields.title = "练习".into();
    editor.fields.score_text = "100".into();
    assert_eq!(editor.draft().unwrap().progress_percent, None);
    for (text, expected) in [
        ("  ", None),
        ("0", Some(0.0)),
        (" 12.75% ", Some(12.75)),
        ("67.25％", Some(67.25)),
        ("100", Some(100.0)),
    ] {
        editor.progress_input = Some(text.into());
        let draft = editor.draft().unwrap();
        assert_eq!(draft.progress_percent, expected);
        assert_eq!(draft.score_text, "100");
        let task = Task::manual(draft, Utc::now()).unwrap();
        assert_eq!(task.state, State::Pending);
        assert_eq!(task.progress_percent, expected);
        assert_eq!(task.score_text, "100");
    }
    for text in ["-1", "100.01", "NaN", "inf", "5.6.7", "%", "50%%", "一半"] {
        editor.progress_input = Some(text.into());
        assert!(editor.draft().is_err(), "{text}");
    }
    editor.progress_input = Some("50".into());
    editor.fields.score_text = "🎓".repeat(100);
    assert!(editor.draft().is_ok());
    editor.fields.score_text.push('分');
    assert!(editor.draft().is_err());
}

#[test]
fn notes_keep_precision_and_clearing_only_overrides_the_edited_field() {
    let mut task = synced_task();
    let mut editor = Editor::new(Some(&task), "");
    editor.fields.notes = "已核对".into();
    let draft = editor.draft().unwrap();
    assert!(!draft.confirm_deadline);
    assert_eq!(draft.deadline_utc, task.deadline_utc);
    assert_eq!(draft.progress_percent, task.progress_percent);
    assert_eq!(draft.score_text, task.score_text);
    task.edit(draft).unwrap();
    assert_eq!(task.overrides, 0);

    editor.progress_input = Some(String::new());
    task.edit(editor.draft().unwrap()).unwrap();
    assert_eq!(task.progress_percent, None);
    assert_eq!(task.score_text, "83.00 / 90");
    assert_eq!(task.overrides, overrides::PROGRESS);

    let mut editor = Editor::new(Some(&task), "");
    editor.fields.score_text.clear();
    task.edit(editor.draft().unwrap()).unwrap();
    assert!(task.score_text.is_empty());
    assert_eq!(task.overrides, overrides::PROGRESS | overrides::SCORE);
}

#[test]
fn revised_deadline_keeps_manual_progress_and_score() {
    let mut task = synced_task();
    task.overrides = overrides::PROGRESS | overrides::SCORE;
    let mut editor = Editor::new(Some(&task), "");
    editor.time = "2027-01-05 14:20:37.125".into();
    let draft = editor.draft().unwrap();
    assert!(!draft.confirm_deadline);
    assert_eq!(draft.progress_percent, task.progress_percent);
    assert_eq!(draft.score_text, task.score_text);
    task.edit(draft).unwrap();
    assert_eq!(
        task.overrides,
        overrides::DEADLINE | overrides::PROGRESS | overrides::SCORE
    );
    assert_eq!(local_text(task.deadline_utc.unwrap()), editor.time);
}

#[test]
fn local_deadline_validates_calendar_seconds_and_start_time() {
    let mut editor = Editor::new(None, "pta");
    editor.fields.deadline_kind = DeadlineKind::Known;
    for input in [
        "",
        "2027-02-29 12:00",
        "2027-03-01 24:00",
        "2027-03-01 08:60",
        "2027-03-01 10:00:60",
        "2027-03-01 10:00:15.1234567890",
        "2027-03-01 10:00 UTC",
    ] {
        editor.time = input.into();
        assert!(editor.draft().is_err(), "{input}");
    }
    editor.time = " 2028-02-29 12:34 ".into();
    let minute = editor.draft().unwrap().deadline_utc.unwrap();
    assert_eq!(local_text(minute), "2028-02-29 12:34");
    editor.time = "2028-02-29 12:34:56".into();
    let exact = minute + TimeDelta::seconds(56);
    assert_eq!(editor.draft().unwrap().deadline_utc, Some(exact));
    editor.fields.begin_utc = Some(exact + TimeDelta::seconds(1));
    assert!(editor.draft().is_err());
    for kind in [DeadlineKind::Unknown, DeadlineKind::None] {
        editor.fields.deadline_kind = kind;
        editor.time = "无效的旧输入".into();
        let draft = editor.draft().unwrap();
        assert_eq!(draft.deadline_kind, kind);
        assert_eq!(draft.deadline_utc, None);
        assert!(!draft.confirm_deadline);
    }
}

#[test]
fn daylight_saving_gaps_and_folds_require_correction() {
    let first = "2027-11-07T01:30:00-04:00"
        .parse::<DateTime<chrono::FixedOffset>>()
        .unwrap();
    let second = "2027-11-07T01:30:00-05:00".parse().unwrap();
    let gap = resolve_local::<chrono::FixedOffset>(MappedLocalTime::None).unwrap_err();
    let fold = resolve_local(MappedLocalTime::Ambiguous(first, second)).unwrap_err();
    assert!(gap.contains("不存在"));
    assert!(fold.contains("重复"));
}

struct Form {
    ctx: egui::Context,
    editor: Editor,
    size: egui::Vec2,
    action: (bool, bool),
}

impl Form {
    fn new(original: Option<&Task>, size: egui::Vec2) -> Self {
        let ctx = egui::Context::default();
        view::theme(&ctx);
        Self {
            ctx,
            editor: Editor::new(original, "pta"),
            size,
            action: (false, false),
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            egui::Panel::right("detail")
                .exact_size(310.)
                .resizable(false)
                .show_separator_line(false)
                .frame(view::panel_frame(18, false))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.action = self.editor.draw(ui);
                    });
                });
        });
        output.textures_delta.clear();
        output
    }

    fn click(&mut self, label: &str) {
        self.frame(vec![]);
        let pos = self
            .frame(vec![])
            .shapes
            .iter()
            .find_map(|s| {
                if let egui::Shape::Text(t) = &s.shape
                    && t.galley.text() == label
                {
                    let center = t.pos + t.galley.size() * 0.5;
                    assert!(s.clip_rect.contains(center), "控件被遮挡：{label}");
                    Some(center)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| panic!("未找到控件：{label}"));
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

    fn type_into(&mut self, hint: &str, text: &str) {
        self.click(hint);
        self.frame(vec![Event::Text(text.into())]);
    }
}

#[test]
fn compact_editor_accepts_progress_score_and_time_then_saves_without_scrolling() {
    let mut form = Form::new(None, vec2(1020., 645.));
    form.editor.fields.title = "练习".into();
    form.click("指定日期");
    form.type_into("2027-01-03 18:00", "2027-01-03 12:34:56");
    form.type_into("0–100，可留空", "42.75");
    form.type_into("如 A+ 或 85/100", "优秀");
    form.click("保存任务");
    assert_eq!(form.action, (true, false));
    let draft = form.editor.draft().unwrap();
    assert_eq!(draft.progress_percent, Some(42.75));
    assert_eq!(draft.score_text, "优秀");
    assert_eq!(
        local_text(draft.deadline_utc.unwrap()),
        "2027-01-03 12:34:56"
    );
}

#[test]
fn synced_editor_restores_or_explicitly_confirms_the_original_deadline() {
    let mut task = synced_task();
    let mut form = Form::new(Some(&task), vec2(1210., 760.));
    form.editor.fields.notes = "长备注\n".repeat(100);
    form.click("确认原截止，不再跟随同步");
    assert!(form.editor.draft().unwrap().confirm_deadline);
    form.click("无截止");
    let changed = form.editor.draft().unwrap();
    assert_eq!(changed.deadline_utc, None);
    assert!(!changed.confirm_deadline);
    form.click("恢复原截止");
    form.click("保存任务");
    assert_eq!(form.action, (true, false));
    task.edit(form.editor.draft().unwrap()).unwrap();
    assert_eq!(task.overrides, 0);

    form.click("确认原截止，不再跟随同步");
    let draft = form.editor.draft().unwrap();
    assert!(draft.confirm_deadline);
    assert_eq!(draft.deadline_utc, task.deadline_utc);
    task.edit(draft).unwrap();
    assert_eq!(task.overrides, overrides::DEADLINE);
    assert_eq!(task.trusted_deadline(), task.deadline_utc);
    form.click("取消");
    assert_eq!(form.action, (false, true));
}
