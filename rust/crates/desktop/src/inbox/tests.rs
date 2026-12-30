use super::*;
use egui::{Event, Pos2, RawInput, Rect};
use study_task_store::{CourseBatch, SyncBatch};

#[test]
fn selected_pta_tasks_separate_history_from_review() {
    let selection = Selection {
        keys: ["selected".into()].into(),
        ..Default::default()
    };
    let task = |title: &str| {
        let mut t = Task::manual(
            Draft {
                title: title.into(),
                platform_id: "pta".into(),
                course_name: "同名课程".into(),
                ..Default::default()
            },
            Utc::now(),
        )
        .unwrap();
        t.source = Source::Pta;
        t.recording_course_key = "selected".into();
        t
    };
    let uncertain = |title| {
        let mut t = task(title);
        t.metadata.insert("NeedsVerification".into(), true.into());
        t
    };
    let mut changed = task("官网要求有变化");
    changed.state = State::Completed;
    changed.overrides |= overrides::STATE;
    changed.platform_observed_state = Some(State::Returned);
    changed.platform_attention_token = "test".into();
    let mut history = uncertain("历史互评");
    history.state = State::NeedsReview;
    history.metadata.insert("PtaMissing".into(), true.into());
    let mut other = task("未选课历史");
    other.recording_course_key = "unselected".into();
    other.metadata.insert("PtaMissing".into(), true.into());
    let mut manual = uncertain("手动记录");
    manual.source = Source::Manual;
    manual.metadata.insert("PtaMissing".into(), true.into());
    let mut unselected = uncertain("未选课互评");
    unselected.recording_course_key = "unselected".into();
    let tasks = [
        history,
        uncertain("时间待核对"),
        other,
        manual,
        changed,
        unselected,
        task("普通任务"),
    ];

    let groups = task_groups(&tasks, &selection);
    assert_eq!(groups.history.len(), 1);
    assert_eq!(groups.history[0].title, "历史互评");
    assert_eq!(groups.review.len(), 2);
    assert_eq!(groups.review[0].title, "时间待核对");
    assert_eq!(groups.review[1].title, "官网要求有变化");
    let empty = task_groups(&tasks, &Selection::default());
    assert!(empty.history.is_empty() && empty.review.is_empty());
}

struct Window {
    ctx: egui::Context,
    app: Dashboard,
    copies: Vec<String>,
}

impl Window {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let app = Dashboard::open(&ctx, Path::new(":memory:"), true).unwrap();
        Self {
            ctx,
            app,
            copies: Vec::new(),
        }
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
        for command in output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copies.push(text);
            }
        }
        output
            .shapes
            .iter()
            .filter_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                let pos = text.pos + text.galley.size() * 0.5;
                (screen.contains(pos) && shape.clip_rect.contains(pos))
                    .then(|| (text.galley.text().to_owned(), pos))
            })
            .collect()
    }

    fn click(&mut self, label: &str) {
        self.frame(vec![]);
        let (_, pos) = self
            .frame(vec![])
            .into_iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("紧凑窗口中未找到 {label}"));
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
}

#[test]
fn compact_inbox_history_jump_reveals_the_saved_task() {
    let mut window = Window::new();
    let app = &mut window.app;
    demo::sync(&mut app.repo, &demo::Scenario::Full).unwrap();
    let selection = app.repo.selection().unwrap();
    let batch = SyncBatch {
        courses: vec![CourseBatch {
            key: selection.keys.first().unwrap().clone(),
            membership_complete: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let now = Utc::now();
    app.repo.record_pta(&selection, &batch, now, now).unwrap();
    app.panel.reload(&app.repo).unwrap();
    app.refresh();
    app.panel.inbox_open = true;
    app.filter.status = StatusFilter::Active;
    app.filter.search = "不匹配".into();
    let title = "排序算法随堂练习";
    let target = app.tasks.iter().find(|t| t.title == title).unwrap();
    assert!(target.missing_from_platform());
    let id = target.id.clone();
    assert_eq!(pending(&app.panel.inbox), 0);
    assert!(app.panel.inbox.retry(None).is_none());
    assert_eq!(app.panel.inbox.latest.as_ref().unwrap().saved, 0);

    window.frame(vec![]);
    let labels = window.frame(vec![]);
    for label in ["待核对任务  ·  0", "历史记录  ·  2", "算法设计", title] {
        assert!(
            labels.iter().any(|(s, p)| s == label && p.x > 710.),
            "{label}"
        );
    }
    assert!(labels.iter().any(|(s, _)| {
        s.contains("该课程最近一次完整列表中未出现")
            && s.contains("保留原记录")
            && s.contains("暂停提醒")
    }));
    window.click(title);
    assert!(!window.app.panel.inbox_open);
    assert_eq!(window.app.selected, id);
    assert!(window.app.filter.search.is_empty() && window.app.filter.status == StatusFilter::All);
    window.frame(vec![]);
    let list = window.frame(vec![]);
    assert!(
        list.iter()
            .any(|(s, p)| s == title && (230.0..700.0).contains(&p.x))
    );

    window.click("同步收件箱");
    window.click("模拟全部同步");
    let labels = window.frame(vec![]);
    assert!(labels.iter().any(|(s, _)| s == "历史记录  ·  0"));
    assert!(!labels.iter().any(|(s, _)| s == title));
}

#[test]
fn compact_inbox_keeps_review_first_and_blocks_jumps_while_editing() {
    let mut window = Window::new();
    window.click("＋ 新建任务");
    window.app.editor.as_mut().unwrap().fields.title = "未保存的草稿".into();
    window.click("模拟部分失败");
    window.click("模拟任务消失");
    window.frame(vec![]);
    let history = "图的遍历与最短路径";
    let review = "进程调度互评";
    let task = window
        .app
        .tasks
        .iter_mut()
        .find(|t| t.title == history)
        .unwrap();
    assert!(task.missing_from_platform());
    task.course_name = "本地别名".into();
    let selected = window.app.selected.clone();
    let labels = window.frame(vec![]);
    let position = |label: &str| {
        labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("未找到 {label}"))
            .1
    };
    assert!(position("待核对任务  ·  1").y < position(review).y);
    assert!(position(review).y < position("历史记录  ·  1").y);
    assert!(position("历史记录  ·  1").y < position(history).y);
    assert!(position("重试失败课程").x < 710.);
    assert!(position("重试本课").x < 710.);
    assert!(labels.iter().any(|(s, _)| s == "连续失败 2 次"));
    assert!(labels.iter().any(|(s, p)| s == "算法设计" && p.x > 710.));
    assert!(labels.iter().any(|(s, _)| s == "状态或时间待核对"));
    for label in [history, review] {
        window.click(label);
        assert!(window.app.panel.inbox_open);
        assert_eq!(window.app.selected, selected);
        assert_eq!(
            window.app.editor.as_ref().unwrap().fields.title,
            "未保存的草稿"
        );
    }
    assert_eq!(pending(&window.app.panel.inbox), 2);
    assert_eq!(window.app.panel.inbox.retry(None).unwrap().keys().len(), 1);
    window.click("重试本课");
    let labels = window.frame(vec![]);
    assert!(labels.iter().any(|(s, _)| s == history));
    assert!(labels.iter().any(|(s, _)| s == "历史记录  ·  1"));
    assert!(
        labels
            .iter()
            .any(|(s, _)| s.contains("该课程最近一次完整列表"))
    );
    let inbox = &window.app.panel.inbox;
    let run = inbox.latest.as_ref().unwrap();
    assert!(run.retry && inbox.retry(None).is_none());
    assert_eq!((run.targeted, run.saved, run.requests), (1, 1, 7));
    assert_eq!(pending(inbox), 1);
    window.click("返回清单");
    window.click("取消");
    assert!(window.app.editor.is_none());
    window.click("同步收件箱");
    window.click(review);
    assert!(!window.app.panel.inbox_open);
    assert!(
        window
            .app
            .tasks
            .iter()
            .any(|t| t.id == window.app.selected && t.title == review)
    );
}

#[test]
fn compact_demo_missing_task_returns_with_same_id_and_local_edits() {
    let mut window = Window::new();
    window.click("同步收件箱");
    let initial = window.frame(vec![]);
    assert!(!initial.iter().any(|(s, _)| s == "模拟任务消失"));
    assert!(window.app.panel.inbox.latest.is_none());

    window.click("模拟全部同步");
    window.frame(vec![]);
    let original = window
        .app
        .tasks
        .iter()
        .find(|t| t.title == "图的遍历与最短路径")
        .unwrap()
        .clone();
    let count = window.app.tasks.len();
    let selection = window.app.panel.inbox.selection.clone();
    window.click("查看任务");
    window.click("编辑");
    let editor = window.app.editor.as_mut().unwrap();
    assert_eq!(editor.original.as_ref().unwrap().id, original.id);
    editor.fields.title = "图论复习".into();
    editor.fields.course_name = "算法课别名".into();
    editor.fields.notes = "再练一次".into();
    editor.fields.priority_override = Some(1);
    window.click("保存任务");
    assert!(window.app.editor.is_none(), "{}", window.app.error);
    window.click("同步收件箱");
    window.click("模拟任务消失");
    let labels = window.frame(vec![]);
    for label in ["历史记录  ·  1", "待核对任务  ·  0", "算法设计", "图论复习"] {
        assert!(
            labels.iter().any(|(s, p)| s == label && p.x > 710.),
            "{label}"
        );
    }
    assert!(!labels.iter().any(|(s, _)| s == "模拟任务消失"));
    assert!(
        labels
            .iter()
            .any(|(s, _)| s.contains("模拟全部同步") && s.contains("恢复"))
    );
    let inbox = &window.app.panel.inbox;
    assert!(inbox.selection == selection);
    let course = &inbox.courses[&original.recording_course_key];
    assert_eq!(course.status, CourseStatus::Complete);
    assert_eq!((course.observed, course.saved), (1, 1));
    let run = inbox.latest.as_ref().unwrap();
    assert!(!run.retry && inbox.retry(None).is_none());
    assert_eq!((run.targeted, run.saved, run.requests), (1, 1, 7));

    let saved_task = |app: &Dashboard| {
        let tasks = app.repo.list().unwrap();
        assert_eq!(tasks.len(), count);
        let task = tasks.into_iter().find(|t| t.id == original.id).unwrap();
        assert_eq!(task.source_key, original.source_key);
        assert_eq!(task.title, "图论复习");
        assert_eq!(task.course_name, "算法课别名");
        assert_eq!(task.notes, "再练一次");
        assert_eq!(task.priority_override, Some(1));
        task
    };
    let history = saved_task(&window.app);
    assert!(history.missing_from_platform() && !history.active());
    assert_eq!(history.deadline_utc, original.deadline_utc);
    window.click("图论复习");
    assert!(!window.app.panel.inbox_open);
    assert_eq!(window.app.selected, original.id);
    window.click("同步收件箱");
    window.click("模拟全部同步");
    let labels = window.frame(vec![]);
    assert!(labels.iter().any(|(s, _)| s == "历史记录  ·  0"));
    assert!(labels.iter().any(|(s, _)| s == "模拟任务消失"));
    let restored = saved_task(&window.app);
    assert!(!restored.missing_from_platform() && restored.active());
    assert!(restored.revision > history.revision);
    assert_eq!(window.app.panel.inbox.latest.as_ref().unwrap().saved, 2);
    assert!(window.app.error.is_empty());

    // Render the same in-memory courses with the normal inbox controls.
    window.app.demo = false;
    let labels = window.frame(vec![]);
    assert!(labels.iter().any(|(s, _)| s == "同步全部"));
    assert!(!labels.iter().any(|(s, _)| s == "模拟任务消失"));
}

#[test]
fn compact_course_health_shows_prior_complete_and_failures_without_duplicate_time() {
    let mut window = Window::new();
    window.app.panel.inbox_open = true;
    let start = Utc::now() - TimeDelta::hours(2);
    let selection = window
        .app
        .repo
        .select_pta(
            &Selection {
                keys: ["course".into()].into(),
                ..Default::default()
            },
            start,
        )
        .unwrap();
    let record = |app: &mut Dashboard, minutes, issue: Option<&'static str>| {
        let at = start + TimeDelta::minutes(minutes);
        let batch = SyncBatch {
            courses: vec![CourseBatch {
                key: "course".into(),
                name: "算法设计".into(),
                membership_complete: issue.is_none(),
                issue,
                ..Default::default()
            }],
            ..Default::default()
        };
        app.repo.record_pta(&selection, &batch, at, at).unwrap();
        app.panel.reload(&app.repo).unwrap();
    };
    let has_health = |labels: &[(String, Pos2)]| {
        labels
            .iter()
            .any(|(s, _)| s.contains("上次完整") || s.contains("连续失败"))
    };
    record(&mut window.app, 0, None);
    let labels = window.frame(vec![]);
    assert!(labels.iter().any(|(s, _)| s == "已读全"));
    assert!(!has_health(&labels));

    record(&mut window.app, 10, Some(pta::NETWORK));
    record(&mut window.app, 20, Some(pta::NETWORK));
    let labels = window.frame(vec![]);
    let local = start.with_timezone(&Local).format("%m-%d %H:%M");
    let expected = format!("连续失败 2 次  ·  上次完整 {local}");
    assert!(
        labels
            .iter()
            .any(|(s, p)| s == expected.as_str() && (230.0..700.0).contains(&p.x))
    );
    assert!(labels.iter().any(|(s, _)| s == "重试本课"));
    assert_eq!(pending(&window.app.panel.inbox), 1);

    window.app.panel.inbox.health.clear();
    let labels = window.frame(vec![]);
    assert!(!has_health(&labels));
    assert!(labels.iter().any(|(s, _)| s == "重试本课"));

    // A global failure starts a new coverage window with no retryable course rows.
    let batch = SyncBatch {
        issue: Some(pta::NETWORK),
        failed_stage: Some("课程目录"),
        ..Default::default()
    };
    let at = start + TimeDelta::minutes(25);
    let app = &mut window.app;
    app.repo.record_pta(&selection, &batch, at, at).unwrap();
    app.panel.reload(&app.repo).unwrap();
    assert!(app.panel.inbox.retry(None).is_none());
    let labels = window.frame(vec![]);
    assert!(labels.iter().any(|(s, _)| s == expected.as_str()));
    assert!(
        !labels
            .iter()
            .any(|(s, _)| s == "重试本课" || s == "重试失败课程")
    );

    record(&mut window.app, 30, None);
    let labels = window.frame(vec![]);
    assert!(!has_health(&labels));
    assert!(!labels.iter().any(|(s, _)| s == "重试本课"));
    assert_eq!(pending(&window.app.panel.inbox), 0);
}

#[test]
fn compact_normal_inbox_offers_diagnostics_before_selection_without_starting_sync() {
    let mut window = Window::new();
    // Keep the in-memory repository and render the normal controls.
    window.app.demo = false;
    window.click("同步收件箱");
    window.click("同步诊断");
    let labels = window.frame(vec![]);
    assert!(labels.iter().any(|(text, _)| {
        text.contains("普通模式") && text.contains("已选 0 门") && text.ends_with("尚未同步")
    }));
    window.click("关闭");
    let labels = window.frame(vec![]);
    for label in ["登录与选课", "自动同步未开启", "同步诊断", "返回清单"] {
        assert!(labels.iter().any(|(text, _)| text == label), "{label}");
    }
    assert!(!labels.iter().any(|(text, _)| text == "复制诊断"));
    assert!(window.copies.is_empty());
    assert!(!window.app.panel.open && !window.app.panel.busy());
    assert!(window.app.repo.pta_inbox().unwrap().latest.is_none());
}

#[test]
fn diagnostics_distinguish_no_run_from_a_global_failure_without_course_rows() {
    let mut repo = Repository::open(":memory:").unwrap();
    let now = Utc::now();
    let selection = repo
        .select_pta(
            &Selection {
                keys: ["synthetic-key".into()].into(),
                automatic: true,
                ..Default::default()
            },
            now,
        )
        .unwrap();
    let initial = diagnostics::report(&repo.pta_inbox().unwrap(), false, true);
    assert!(initial.contains("普通模式 · 当前忙碌 · 自动同步开启"));
    assert!(initial.contains("已选 1 门 · 连续失败 0 门"));
    assert!(initial.contains("完整 0 · 待核对 0 · 失败 0 · 无结果 1"));
    assert!(initial.ends_with("尚未同步"));
    assert!(!initial.contains("本次目标") && !initial.contains("全局失败"));

    let batch = SyncBatch {
        issue: Some(pta::LOGIN),
        failed_stage: Some("登录检查"),
        requests: 1,
        ..Default::default()
    };
    repo.record_pta(&selection, &batch, now, now).unwrap();
    let report = diagnostics::report(&repo.pta_inbox().unwrap(), false, false);
    assert!(report.contains("普通模式 · 当前空闲 · 自动同步开启"));
    assert!(report.contains("完整 0 · 待核对 0 · 失败 0 · 无结果 1"));
    assert!(report.contains("上次全量同步 · 全局失败\n失败阶段 身份校验 · 原因 登录"));
    assert!(report.ends_with("本次目标 1 门 · 读取 0 门 · 请求 1 次 · 保存 0 项"));
    for raw in ["尚未同步", "synthetic-key", pta::LOGIN, "登录检查"] {
        assert!(!report.contains(raw));
    }
}

#[test]
fn compact_diagnostics_copy_only_the_reviewed_safe_text_even_if_a_retry_failed() {
    let mut window = Window::new();
    let app = &mut window.app;
    let now = Utc::now();
    let key = "synthetic-private-id";
    let selection = app
        .repo
        .select_pta(
            &Selection {
                keys: [key.into()].into(),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    let batch = SyncBatch {
        courses: vec![CourseBatch {
            key: key.into(),
            name: "合成私有课名".into(),
            issue: Some("网络异常\nhttps://example.invalid/synthetic-only"),
            ..Default::default()
        }],
        ..Default::default()
    };
    for _ in 0..2 {
        app.repo.record_pta(&selection, &batch, now, now).unwrap();
    }
    let retry = app.repo.pta_inbox().unwrap().retry(None).unwrap();
    let failure = SyncBatch {
        retry: Some(retry),
        issue: Some("需要重新登录\n合成账号占位"),
        failed_stage: Some("课程目录\nC:\\synthetic\\private"),
        requests: 2,
        ..Default::default()
    };
    app.repo.record_pta(&selection, &failure, now, now).unwrap();
    app.panel.reload(&app.repo).unwrap();
    app.panel.status = "合成进度详情".into();
    app.panel.inbox_open = true;
    let task = &mut app.tasks[0];
    task.source = Source::Pta;
    task.recording_course_key = key.into();
    task.title = "合成私有标题".into();
    task.notes = "合成作答占位".into();
    task.metadata
        .insert("NeedsVerification".into(), true.into());

    // Exact equality covers every byte, including unknown fields, keys and times.
    let expected = concat!(
        "PTA 同步诊断 · 应用版本 ",
        env!("CARGO_PKG_VERSION"),
        "\n演示模式 · 当前空闲 · 自动同步关闭\n\n",
        "已选 1 门 · 连续失败 1 门\n",
        "覆盖  完整 0 · 待核对 0 · 失败 1 · 无结果 0\n",
        "待核对与失败分类  其他 1\n\n",
        "上次重试 · 全局失败\n失败阶段 其他 · 原因 其他\n",
        "本次目标 1 门 · 读取 0 门 · 请求 2 次 · 保存 0 项"
    );
    window.click("同步诊断");
    let labels = window.frame(vec![]);
    assert!(labels.iter().any(|(text, _)| text == expected));
    assert!(labels.iter().any(|(text, _)| text.contains("不会自动发送")));
    assert!(window.copies.is_empty());

    // A refreshed snapshot must not change the already displayed copy payload.
    window.app.panel.inbox.latest.as_mut().unwrap().requests = 9;
    window.click("复制诊断");
    assert_eq!(window.copies, [expected]);
    window.click("关闭");
    assert!(window.app.panel.inbox_open);
    window.click("同步诊断");
    let labels = window.frame(vec![]);
    assert!(labels.iter().any(|(text, _)| text.contains("请求 9 次")));
    assert!(!labels.iter().any(|(text, _)| text == "已请求复制"));
    window.click("关闭");
    assert_eq!(window.copies, [expected]);
}

#[test]
fn compact_demo_diagnostics_keep_coverage_separate_from_the_last_retry() {
    let mut window = Window::new();
    window.click("模拟部分失败");
    let labels = window.frame(vec![]);
    for label in [
        "同步诊断",
        "离线模拟",
        "重试失败课程",
        "模拟全部同步",
        "模拟任务消失",
        "重试本课",
        "返回清单",
    ] {
        assert!(
            labels
                .iter()
                .any(|(s, p)| s == label && (230.0..700.0).contains(&p.x)),
            "{label}"
        );
    }
    window.click("同步诊断");
    let partial = diagnostics::report(&window.app.panel.inbox, true, false);
    assert!(partial.contains("已选 3 门 · 连续失败 1 门"));
    assert!(partial.contains("完整 1 · 待核对 1 · 失败 1 · 无结果 0"));
    assert!(partial.contains("状态或时间 1") && partial.contains("网络 1"));
    assert!(partial.contains("上次全量同步 · 有异常（网络）"));
    assert!(partial.ends_with("本次目标 3 门 · 读取 3 门 · 请求 12 次 · 保存 3 项"));
    assert!(!partial.contains(pta::NETWORK) && !partial.contains(study_task_store::REVIEW));
    window.click("关闭");
    assert!(window.copies.is_empty());

    window.click("重试失败课程");
    window.click("同步诊断");
    let retry = diagnostics::report(&window.app.panel.inbox, true, false);
    assert!(retry.contains("已选 3 门 · 连续失败 0 门"));
    assert!(retry.contains("完整 2 · 待核对 1 · 失败 0 · 无结果 0"));
    assert!(retry.contains("状态或时间 1") && !retry.contains("网络"));
    assert!(retry.contains("上次重试 · 完成"));
    assert!(retry.ends_with("本次目标 1 门 · 读取 1 门 · 请求 7 次 · 保存 1 项"));
    window.click("复制诊断");
    window.click("关闭");
    assert_eq!(window.copies, [retry]);
    window.click("返回清单");
    assert!(!window.app.panel.inbox_open);
}
