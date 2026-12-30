//! Task rows and details share date, state and emphasis rules.
use super::*;
use egui::Align;

const HISTORY_LABEL: &str = "历史任务";

fn status(t: &Task) -> &'static str {
    if t.attention() {
        return "官网要求有变化";
    }
    match t.state {
        State::Pending => "待办",
        State::Completed => "已完成",
        State::Ignored => "已忽略",
        State::Returned => "被打回",
        State::NeedsReview => "待核对",
    }
}

fn progress_and_score(t: &Task) -> Option<String> {
    match (t.progress_percent, t.score_text.trim()) {
        (None, "") => None,
        (Some(p), "") => Some(format!("进度 {p}%")),
        (None, score) => Some(format!("成绩 {score}")),
        (Some(p), score) => Some(format!("进度 {p}%  ·  成绩 {score}")),
    }
}

fn deadline(t: &Task) -> String {
    if t.deadline_kind == DeadlineKind::None {
        return "无截止时间".into();
    }
    let Some(d) = t.usable_deadline() else {
        return "时间未知".into();
    };
    let prefix = if t.trusted_deadline().is_some() {
        ""
    } else if t.deadline_evidence == Evidence::InferredYear {
        "年份推定 · "
    } else {
        "约 "
    };
    format!(
        "{prefix}{}",
        d.with_timezone(&Local).format("%Y-%m-%d %H:%M")
    )
}

fn review_required(t: &Task) -> bool {
    t.state == State::NeedsReview || t.needs_verification()
}

fn task_colors(t: &Task, now: DateTime<Utc>) -> (Color32, Color32) {
    if t.missing_from_platform() {
        (MUTED, Color32::from_rgb(237, 240, 246))
    } else if t.attention() {
        (RED, Color32::from_rgb(255, 235, 232))
    } else if review_required(t) {
        (AMBER, Color32::from_rgb(255, 244, 219))
    } else if t.state == State::Ignored {
        (MUTED, PAPER)
    } else if !t.active() {
        (GREEN, Color32::from_rgb(224, 248, 240))
    } else if t.priority(now) <= 1 {
        (RED, Color32::from_rgb(255, 235, 232))
    } else {
        (BLUE, PALE)
    }
}

fn row_status(t: &Task, now: DateTime<Utc>) -> String {
    if t.missing_from_platform() {
        return HISTORY_LABEL.into();
    }
    if t.attention() {
        return status(t).into();
    }
    if review_required(t) {
        return if t.state == State::NeedsReview {
            "待核对".into()
        } else {
            format!("{}  ·  待核对", status(t))
        };
    }
    if !t.active() {
        return status(t).into();
    }
    match t.priority(now) {
        0 if t.trusted_deadline().is_none() => "预计已到期".into(),
        0 if t.state == State::Returned => "已到期  ·  被打回".into(),
        0 => "已到期".into(),
        priority => format!("P{priority}  ·  {}", status(t)),
    }
}

pub const ROW_HEIGHT: f32 = 66.;

pub fn row(ui: &mut Ui, t: &Task, on: bool, now: DateTime<Utc>) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let p = ui.painter();
    let fill = if on {
        Color32::from_rgb(242, 245, 255)
    } else if response.hovered() {
        PAPER
    } else {
        Color32::WHITE
    };
    p.rect(
        rect,
        14,
        fill,
        Stroke::new(1.3, if on { ACCENT } else { Color32::WHITE }),
        egui::StrokeKind::Inside,
    );
    if on {
        p.rect_filled(
            Rect::from_center_size(rect.left_center() + vec2(4., 0.), vec2(4., 31.)),
            3,
            ACCENT,
        );
    }
    let (color, tint) = task_colors(t, now);
    let label = row_status(t, now);
    let corner = rect.right_top() + vec2(-15., 10.);
    let badge = p.layout_no_wrap(label, FontId::proportional(13.), color);
    let badge_width = badge.size().x + 18.;
    let pill = Rect::from_min_size(corner - vec2(badge_width, 0.), vec2(badge_width, 23.));
    p.rect_filled(pill, 12, tint);
    p.galley(pill.center() - badge.size() * 0.5, badge, color);
    let due = p.text(
        corner + vec2(0., 37.),
        Align2::RIGHT_CENTER,
        deadline(t),
        FontId::proportional(13.),
        MUTED,
    );
    let left = rect.left_top() + vec2(18., 10.);
    let title_area = Rect::from_min_max(left, pill.left_bottom() - vec2(12., 0.));
    single_line(p, &t.title, title_area, 16., INK);
    let mut sub = platform_name(&t.platform_id).to_string();
    if let Some(summary) = progress_and_score(t) {
        sub.push_str("  ·  ");
        sub.push_str(&summary);
    }
    if !t.course_name.is_empty() {
        sub.push_str("   /   ");
        sub.push_str(&t.course_name);
    }
    p.circle_filled(left + vec2(4., 37.), 3.5, source_tint(&t.platform_id));
    let course_area = Rect::from_min_max(
        left + vec2(13., 26.),
        egui::pos2(due.left() - 12., left.y + 48.),
    );
    single_line(p, &sub, course_area, 13., MUTED);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub(crate) fn time_left(t: &Task, now: DateTime<Utc>) -> Option<String> {
    if !t.active() || review_required(t) {
        return None;
    }
    let delta = t.trusted_deadline()? - now;
    if delta.is_zero() {
        return Some("已到期".into());
    }
    let prefix = if delta < TimeDelta::zero() {
        "已逾期"
    } else {
        "还剩"
    };
    let minutes = delta.num_minutes().unsigned_abs();
    let span = match minutes {
        0 => "不足 1 分钟".to_owned(),
        1..60 => format!("{minutes} 分钟"),
        60..1440 => format!("{} 小时 {} 分钟", minutes / 60, minutes % 60),
        _ => format!("{} 天 {} 小时", minutes / 1440, minutes / 60 % 24),
    };
    Some(format!("{prefix} {span}"))
}

pub enum Action {
    Edit,
    Open,
    Study,
    QuickStudy,
    Change(Change),
}
pub fn detail(
    ui: &mut Ui,
    t: &Task,
    now: DateTime<Utc>,
    enabled: bool,
    has_link: bool,
    demo: bool,
    states: &std::collections::HashMap<String, String>,
) -> Option<Action> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("任务详情").size(16.).color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if ui.button("编辑").clicked() {
                action = Some(Action::Edit);
            }
            if ui
                .button(egui::RichText::new("学习助手").color(BLUE))
                .on_hover_text("搜题、作答、提交与课程连播")
                .clicked()
            {
                action = Some(Action::Study);
            }
        });
    });
    ui.add_space(6.);
    ui.label(RichText::new(&t.title).size(21.).strong());
    let (color, tint) = task_colors(t, now);
    let history = t.missing_from_platform();
    let priority = t.priority(now);
    ui.horizontal_wrapped(|ui| {
        Frame::NONE
            .fill(tint)
            .corner_radius(12)
            .inner_margin(Margin::symmetric(10, 3))
            .show(ui, |ui| {
                let label = if history { HISTORY_LABEL } else { status(t) };
                ui.label(RichText::new(label).color(color).size(13.));
            });
        if history {
            caption(ui, &format!("记录状态 · {}", status(t)));
        } else if priority > 0 {
            let origin = if t.priority_override.is_some() {
                "手动"
            } else {
                "自动"
            };
            caption(ui, &format!("{origin}优先级 P{priority}"));
        }
    });
    if history {
        caption(
            ui,
            "PTA 官网列表里未找到此任务。已保留记录，暂停倒计时和提醒。任务重现后按原设置恢复。",
        );
    }
    ui.separator();
    caption(ui, "来源与课程");
    ui.label(format!(
        "{}  ·  {}",
        platform_name(&t.platform_id),
        if t.course_name.is_empty() {
            "未填写课程"
        } else {
            &t.course_name
        }
    ));
    if let Some(summary) = progress_and_score(t) {
        ui.label(summary);
    }
    ui.add_space(4.);
    Frame::NONE
        .fill(PAPER)
        .inner_margin(13)
        .corner_radius(14)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            caption(
                ui,
                if history {
                    "记录的截止时间（本地）"
                } else {
                    "截止时间（本地）"
                },
            );
            ui.label(RichText::new(deadline(t)).size(16.));
            if let Some(remaining) = time_left(t, now) {
                ui.colored_label(color, remaining);
            }
        });
    let can_open = has_link && !demo;
    let can_quick = (demo || has_link) && t.active() && !history;
    if can_open || can_quick {
        ui.horizontal_wrapped(|ui| {
            if can_quick {
                let label = if demo { "一键试答" } else { "一键作答" };
                if ui
                    .add(primary(label))
                    .on_hover_text("只填匹配题，不会提交")
                    .clicked()
                {
                    action = Some(Action::QuickStudy);
                }
            }
            if can_open && ui.button("打开官网任务").clicked() {
                action = Some(Action::Open);
            }
        });
    }
    if t.source == Source::Pta {
        if t.needs_verification() {
            ui.colored_label(RED, "最新状态或时间待核对");
        }
        ui.collapsing("官网状态与时间依据", |ui| {
            if let Some(begin) = t.begin_utc {
                ui.label(format!(
                    "开放时间（本地）  {}",
                    begin.with_timezone(&Local).format("%Y-%m-%d %H:%M")
                ));
            }
            for field in [
                "PlatformStatusText",
                "PlatformListTimeText",
                "DisplayedTimeText",
                "DetailTimeText",
                "CollectedAtUtc",
            ] {
                if let Some(v) = t.metadata.get(field).and_then(|v| v.as_str())
                    && !v.trim().is_empty()
                {
                    ui.label(v);
                }
            }
        });
    }
    if !t.notes.is_empty() {
        caption(ui, "备注");
        ui.label(&t.notes);
    }
    ui.add_space(4.);
    Frame::NONE
        .fill(if history {
            tint
        } else {
            Color32::from_rgb(235, 248, 246)
        })
        .inner_margin(13)
        .corner_radius(14)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if history {
                caption(ui, "提醒计划 · 已暂停");
                return;
            }
            caption(
                ui,
                if enabled {
                    "提醒计划 · 已启用"
                } else {
                    "提醒计划 · 未启用推送"
                },
            );
            let plans = t.plans(now);
            if plans.is_empty() {
                ui.label("暂无定时提醒");
            }
            for p in plans {
                let label = match p.kind {
                    Kind::DueSoon => "临期",
                    Kind::Overdue => "逾期",
                    Kind::NewTask => "新增",
                    Kind::PlatformChanged => "变化",
                };
                if let Some(d) = DateTime::from_timestamp_millis(p.due_ms) {
                    ui.label(format!(
                        "{label}   {}   {}",
                        d.with_timezone(&Local).format("%m-%d %H:%M"),
                        match states.get(&p.id).map(String::as_str) {
                            Some("requested") => "已发送",
                            Some("failed") => "投递失败",
                            Some("processing") => "投递中",
                            None => "未安排",
                            _ => "",
                        }
                    ));
                }
            }
        });
    ui.add_space(4.);
    let (label, next) = if t.state == State::Completed {
        ("恢复待办", State::Pending)
    } else {
        ("标记完成", State::Completed)
    };
    if ui
        .add_sized([ui.available_width(), 36.], primary(label))
        .clicked()
    {
        action = Some(Action::Change(Change::SetState(next)));
    }
    if t.attention() && ui.button("已核对官网变化").clicked() {
        action = Some(Action::Change(Change::Acknowledge));
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(
        ctx: &egui::Context,
        t: &Task,
        now: DateTime<Utc>,
        has_link: bool,
        demo: bool,
        width: f32,
        events: Vec<egui::Event>,
    ) -> (Vec<(String, Rect)>, Option<Action>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 900.))),
            events,
            ..Default::default()
        };
        let mut action = None;
        let mut output = ctx.run_ui(input, |ui| {
            row(ui, t, true, now);
            action = detail(ui, t, now, true, has_link, demo, &Default::default());
        });
        output.textures_delta.clear();
        let text = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_owned(),
                    Rect::from_min_size(text.pos, text.galley.size()),
                )),
                _ => None,
            })
            .collect();
        (text, action)
    }

    fn labels(t: &Task, now: DateTime<Utc>, has_link: bool, demo: bool) -> Vec<String> {
        let ctx = egui::Context::default();
        let (text, action) = frame(&ctx, t, now, has_link, demo, 460., vec![]);
        assert!(action.is_none());
        text.into_iter().map(|(label, _)| label).collect()
    }

    fn practice_task(now: DateTime<Utc>) -> Task {
        Task::manual(
            Draft {
                title: "练习".into(),
                platform_id: "pta".into(),
                ..Default::default()
            },
            now,
        )
        .unwrap()
    }

    #[test]
    fn quick_study_requires_an_active_task_and_a_link_unless_offline() {
        let now = Utc::now();
        let mut t = practice_task(now);
        let buttons = |t: &Task, has_link, demo| {
            labels(t, now, has_link, demo)
                .into_iter()
                .filter(|s| matches!(s.as_str(), "一键作答" | "一键试答" | "打开官网任务"))
                .collect::<Vec<_>>()
        };
        assert_eq!(buttons(&t, true, false), ["一键作答", "打开官网任务"]);
        assert!(buttons(&t, false, false).is_empty());
        assert_eq!(buttons(&t, false, true), ["一键试答"]);
        assert_eq!(buttons(&t, true, true), ["一键试答"]);
        for state in [State::Completed, State::Ignored] {
            t.state = state;
            assert_eq!(buttons(&t, true, false), ["打开官网任务"]);
            assert!(buttons(&t, false, true).is_empty());
        }
    }

    #[test]
    fn narrow_detail_dispatches_quick_study_once_on_click() {
        let now = Utc::now();
        let t = practice_task(now);
        for (demo, label) in [(false, "一键作答"), (true, "一键试答")] {
            let ctx = egui::Context::default();
            let width = 220.;
            let draw = |events| frame(&ctx, &t, now, !demo, demo, width, events);
            let (text, action) = draw(vec![]);
            assert!(action.is_none());
            let rect = text.iter().find(|(s, _)| s == label).unwrap().1;
            assert!(rect.left() >= 0. && rect.right() <= width);
            let pos = rect.center();
            let click = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            assert!(draw(vec![egui::Event::PointerMoved(pos)]).1.is_none());
            assert!(draw(vec![click(true)]).1.is_none());
            assert!(matches!(
                draw(vec![click(false)]).1,
                Some(Action::QuickStudy)
            ));
            assert!(draw(vec![]).1.is_none());
        }
    }

    #[test]
    fn row_and_detail_show_manual_p1_progress_and_score_without_a_date() {
        let now = Utc::now();
        let mut t = Task::manual(
            Draft {
                title: "随堂练习".into(),
                platform_id: "pta".into(),
                course_name: "长课程".repeat(50),
                priority_override: Some(1),
                progress_percent: Some(42.5),
                score_text: "17 / 20".into(),
                ..Default::default()
            },
            now,
        )
        .unwrap();
        for (source, kind) in [
            (Source::Manual, DeadlineKind::Unknown),
            (Source::Pta, DeadlineKind::None),
        ] {
            t.source = source;
            t.deadline_kind = kind;
            let text = labels(&t, now, true, false);
            for expected in [
                "P1  ·  待办",
                "手动优先级 P1",
                "学习助手",
                "编辑",
                "标记完成",
            ] {
                assert!(text.iter().any(|s| s == expected), "{expected}");
            }
            assert_eq!(
                text.iter()
                    .filter(|s| s.contains("进度 42.5%") && s.contains("成绩 17 / 20"))
                    .count(),
                2
            );
            assert!(!text.iter().any(|s| s == "自动优先级 P4"));
        }
        t.progress_percent = None;
        assert_eq!(progress_and_score(&t).as_deref(), Some("成绩 17 / 20"));
        t.score_text.clear();
        assert_eq!(progress_and_score(&t), None);
        t.progress_percent = Some(0.);
        assert_eq!(progress_and_score(&t).as_deref(), Some("进度 0%"));
    }

    #[test]
    fn history_has_its_own_badge_and_countdown_resumes_on_return() {
        let now = Utc::now();
        let mut t = Task::manual(
            Draft {
                title: "排序练习".into(),
                platform_id: "pta".into(),
                deadline_kind: DeadlineKind::Known,
                deadline_utc: Some(now + TimeDelta::hours(1)),
                ..Default::default()
            },
            now,
        )
        .unwrap();
        t.source = Source::Pta;
        t.deadline_evidence = Evidence::PlatformDate;
        t.metadata.insert("PtaMissing".into(), true.into());
        assert!(time_left(&t, now).is_none());
        let text = labels(&t, now, true, false);
        assert_eq!(text.iter().filter(|s| *s == "历史任务").count(), 2);
        assert!(text.iter().any(|s| s.contains("官网列表里未找到")));
        assert!(text.iter().any(|s| s == "提醒计划 · 已暂停"));
        assert!(text.iter().any(|s| s == "打开官网任务"));
        assert!(!text.iter().any(|s| s == "一键作答"));
        assert!(!labels(&t, now, false, true).iter().any(|s| s == "一键试答"));
        assert!(!text.iter().any(|s| s.contains("优先级")));
        assert!(!text.iter().any(|s| s.contains("还剩")));
        t.state = State::NeedsReview;
        assert_eq!(row_status(&t, now), "历史任务");
        t.state = State::Pending;
        t.metadata.remove("PtaMissing");
        assert!(labels(&t, now, true, false).iter().any(|s| s == "一键作答"));
        assert_eq!(row_status(&t, now), "P1  ·  待办");
        assert_eq!(time_left(&t, now).as_deref(), Some("还剩 1 小时 0 分钟"));
    }
}
