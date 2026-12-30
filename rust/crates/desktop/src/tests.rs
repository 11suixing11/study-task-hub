use super::*;
use egui::{Event, Pos2, RawInput, Rect, vec2};
use tempfile::tempdir;

fn frame(app: &mut Dashboard, ctx: &egui::Context, events: Vec<Event>) -> Vec<(String, Pos2)> {
    frame_at(app, ctx, events, vec2(1210., 760.))
}
fn frame_at(
    app: &mut Dashboard,
    ctx: &egui::Context,
    events: Vec<Event>,
    size: egui::Vec2,
) -> Vec<(String, Pos2)> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        app.poll_study(ctx);
        app.draw(ui);
    });
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => {
                Some((t.galley.text().to_string(), t.pos + t.galley.size() * 0.5))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn compact_window_keeps_controls_visible_and_counts_only_filtered_active_tasks() {
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, Path::new(":memory:"), true).unwrap();
    app.simulate_pta();
    let size = vec2(1020., 645.);
    frame_at(&mut app, &ctx, vec![], size);
    let labels = frame_at(&mut app, &ctx, vec![], size);
    for name in [
        "＋ 新建任务",
        "模拟部分失败",
        "刷新清单",
        "重置",
        "标记完成",
        "待办 6 项  ·  24 小时内截止 3 项",
    ] {
        assert!(
            labels.iter().any(|(v, pos)| v == name
                && Rect::from_min_size(Pos2::ZERO, size)
                    .shrink(18.)
                    .contains(*pos)),
            "{name}"
        );
    }
    app.filter.platform = "pta".into();
    let labels = frame_at(&mut app, &ctx, vec![], size);
    assert!(labels.iter().any(|(s, _)| s == "共 4 项"));
    assert!(
        labels
            .iter()
            .any(|(s, _)| s == "待办 3 项  ·  24 小时内截止 2 项")
    );
    app.filter.search = "unmatched".into();
    click(&mut app, &ctx, "清除筛选");
    assert!(app.filter.search.is_empty() && app.filter.platform.is_empty());
}

#[test]
fn countdown_requires_trusted_date_and_an_active_task() {
    let now = Utc::now();
    let mut task = Task::manual(
        Draft {
            title: "测试".into(),
            platform_id: "pta".into(),
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some(now + TimeDelta::minutes(125)),
            ..Default::default()
        },
        now,
    )
    .unwrap();
    assert_eq!(
        view::time_left(&task, now).as_deref(),
        Some("还剩 2 小时 5 分钟")
    );
    assert_eq!(
        view::time_left(&task, now + TimeDelta::minutes(125)).as_deref(),
        Some("已到期")
    );
    assert_eq!(
        view::time_left(&task, now + TimeDelta::minutes(126)).as_deref(),
        Some("已逾期 1 分钟")
    );
    task.state = State::Completed;
    assert!(view::time_left(&task, now).is_none());
    task.state = State::Pending;
    task.source = Source::Pta;
    task.deadline_evidence = Evidence::InferredYear;
    assert!(view::time_left(&task, now).is_none());
    task.deadline_evidence = Evidence::PlatformDate;
    assert!(view::time_left(&task, now).is_some());
    task.metadata
        .insert("NeedsVerification".into(), true.into());
    assert!(view::time_left(&task, now).is_none());
}

#[test]
fn expired_or_estimated_deadlines_never_mask_platform_review() {
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, Path::new(":memory:"), true).unwrap();
    let now = Utc::now();
    let mut task = Task::manual(
        Draft {
            title: "长标题".repeat(80),
            course_name: "长课程".repeat(60),
            platform_id: "pta".into(),
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some(now - TimeDelta::hours(2)),
            ..Default::default()
        },
        now,
    )
    .unwrap();
    task.source = Source::Pta;
    task.deadline_evidence = Evidence::InferredYear;
    let mut check = |task: &Task, label: &str| {
        app.tasks = vec![task.clone()];
        let labels = frame_at(&mut app, &ctx, vec![], vec2(1020., 645.));
        assert!(
            labels
                .iter()
                .any(|(s, pos)| s == label && (230.0..695.0).contains(&pos.x)),
            "{label}"
        );
        assert!(!labels.iter().any(|(s, _)| s == "已到期"));
    };
    check(&task, "预计已到期");
    task.metadata
        .insert("NeedsVerification".into(), true.into());
    check(&task, "待办  ·  待核对");
    task.state = State::Completed;
    task.overrides |= overrides::STATE;
    task.platform_observed_state = Some(State::Returned);
    task.platform_attention_token = "test".into();
    check(&task, "官网要求有变化");
}

#[test]
fn empty_database_distinguishes_first_start_from_incomplete_sync() {
    use study_task_store::{CourseBatch, Selection, SyncBatch};
    let dir = tempdir().unwrap();
    let ctx = egui::Context::default();
    let db = dir.path().join("empty.db");
    let mut app = Dashboard::open(&ctx, &db, false).unwrap();
    assert!(
        frame(&mut app, &ctx, vec![])
            .iter()
            .any(|(s, _)| s == "记录第一项学习任务")
    );
    click(&mut app, &ctx, "登录与选课");
    assert!(app.panel.open);
    app.panel.open = false;
    let now = Utc::now();
    let sel = app
        .repo
        .select_pta(
            &Selection {
                keys: ["example".into()].into(),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    app.panel.reload(&app.repo).unwrap();
    assert!(
        frame(&mut app, &ctx, vec![])
            .iter()
            .any(|(s, _)| s == "课程同步尚未完成")
    );
    let batch = SyncBatch {
        courses: vec![CourseBatch {
            key: "example".into(),
            issue: Some("网络异常"),
            ..Default::default()
        }],
        ..Default::default()
    };
    app.repo.record_pta(&sel, &batch, now, Utc::now()).unwrap();
    app.panel.reload(&app.repo).unwrap();
    let labels = frame(&mut app, &ctx, vec![]);
    assert!(labels.iter().any(|(s, _)| s == "课程同步尚未完成"));
    assert!(!labels.iter().any(|(s, _)| s == "记录第一项学习任务"));
    click(&mut app, &ctx, "查看同步收件箱");
    assert!(app.panel.inbox_open);
    assert!(!dir.path().join("webview-profile-pta").exists());
}

#[test]
fn inbox_jump_reveals_task_below_the_fold_in_a_long_list() {
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, Path::new(":memory:"), true).unwrap();
    let now = Utc::now();
    for i in 0..45 {
        app.repo
            .create(
                Draft {
                    title: format!("测试项目 {i}"),
                    platform_id: "pta".into(),
                    deadline_kind: DeadlineKind::Known,
                    deadline_utc: Some(now + TimeDelta::minutes(i + 1)),
                    ..Default::default()
                },
                now,
            )
            .unwrap();
    }
    app.simulate_partial();
    frame(&mut app, &ctx, vec![]);
    click(&mut app, &ctx, "进程调度互评");
    frame(&mut app, &ctx, vec![]);
    let labels = frame(&mut app, &ctx, vec![]);
    assert!(labels.iter().any(|(s, pos)| s == "进程调度互评"
        && (230.0..880.0).contains(&pos.x)
        && (310.0..740.0).contains(&pos.y)));
    assert!(!labels.iter().any(|(s, _)| s == "测试项目 0"));
}
fn click(app: &mut Dashboard, ctx: &egui::Context, label: &str) {
    frame(app, ctx, vec![]);
    let labels = frame(app, ctx, vec![]);
    let pos = labels
        .iter()
        .find(|(v, _)| v == label)
        .unwrap_or_else(|| panic!("missing control {label}"))
        .1;
    frame(app, ctx, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            app,
            ctx,
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }
}
#[test]
fn create_edit_complete_restore_and_restart() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("preview.db");
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, &db, false).unwrap();
    click(&mut app, &ctx, "＋ 新建任务");
    let editor = app.editor.as_mut().unwrap();
    editor.fields.title = "课堂练习".into();
    editor.fields.deadline_kind = DeadlineKind::Known;
    editor.time = "2027-02-30 10:00".into();
    click(&mut app, &ctx, "保存任务");
    assert!(app.tasks.is_empty());
    assert!(!app.error.is_empty());
    app.editor.as_mut().unwrap().time = "2027-01-10 11:00".into();
    click(&mut app, &ctx, "保存任务");
    assert_eq!(app.tasks.len(), 1);
    click(&mut app, &ctx, "编辑");
    app.editor.as_mut().unwrap().fields.notes = "本地草稿".into();
    click(&mut app, &ctx, "保存任务");
    assert_eq!(app.tasks[0].notes, "本地草稿");
    click(&mut app, &ctx, "标记完成");
    assert_eq!(app.tasks[0].state, State::Completed);
    click(&mut app, &ctx, "恢复待办");
    assert_eq!(app.tasks[0].state, State::Pending);
    drop(app);
    let app = Dashboard::open(&ctx, &db, false).unwrap();
    assert_eq!(app.tasks[0].revision, 4);
    assert_eq!(app.tasks[0].title, "课堂练习");
}
#[test]
fn demo_never_opens_disk_and_filters_by_platform() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("must-not-exist.db");
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, &db, true).unwrap();
    click(&mut app, &ctx, "PTA");
    assert_eq!(app.filter.platform, "pta");
    assert_eq!(app.filter.apply(&app.tasks, Utc::now(), &Local).len(), 2);
    click(&mut app, &ctx, "全部任务");
    assert!(app.filter.platform.is_empty());
    assert!(!db.exists());
}
#[test]
fn simulated_pta_updates_one_list_without_network() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("demo.db");
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, &db, true).unwrap();
    for _ in 0..2 {
        click(&mut app, &ctx, "模拟 PTA 同步");
        assert_eq!(app.tasks.len(), 8);
    }
    assert_eq!(
        app.tasks
            .iter()
            .filter(|t| t.source == Source::Pta && t.active())
            .count(),
        1
    );
    assert_eq!(app.links.len(), 2);
    assert!(app.panel.status.contains("完整 1/1"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn inbox_actions_recover_only_failed_class_and_link_to_review() {
    use study_task_store::CourseStatus::*;
    for button in ["重试本课", "重试失败课程"] {
        let dir = tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = Dashboard::open(&ctx, &dir.path().join("unused.db"), true).unwrap();
        click(&mut app, &ctx, "模拟部分失败");
        assert!(app.panel.inbox_open);
        assert_eq!(app.tasks.len(), 9);
        let inbox = &app.panel.inbox;
        assert_eq!(inbox.count(Failed), 1);
        assert_eq!(inbox.count(Review), 1);
        assert_eq!(inbox.count(Complete), 1);
        let selection = inbox.selection.clone();
        click(&mut app, &ctx, button);
        let labels = frame(&mut app, &ctx, vec![]);
        assert_eq!(app.tasks.len(), 10);
        assert!(
            !labels
                .iter()
                .any(|(t, _)| t.starts_with("重试失败") || t == "重试本课")
        );
        let inbox = &app.panel.inbox;
        let run = inbox.latest.as_ref().unwrap();
        assert!(run.retry && inbox.selection == selection);
        assert_eq!((run.targeted, run.saved, run.requests), (1, 1, 7));
        assert_eq!((inbox.count(Complete), inbox.count(Review)), (2, 1));
        assert!(
            app.tasks
                .iter()
                .all(|t| t.source != Source::Pta || t.revision == 1)
        );
        click(&mut app, &ctx, "进程调度互评");
        assert!(!app.panel.inbox_open);
        assert!(
            app.tasks
                .iter()
                .any(|t| t.id == app.selected && t.title == "进程调度互评")
        );
        click(&mut app, &ctx, "同步收件箱");
        click(&mut app, &ctx, "查看任务");
        assert!(!app.panel.inbox_open);
        assert_eq!(app.filter.apply(&app.tasks, Utc::now(), &Local).len(), 1);
        assert!(app.error.is_empty());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn inbox_is_passive_before_first_sync_and_restores_saved_coverage() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("preview.db");
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, &db, false).unwrap();
    click(&mut app, &ctx, "同步收件箱");
    let labels = frame(&mut app, &ctx, vec![]);
    assert!(labels.iter().any(|(v, _)| v == "登录与选课"));
    assert!(
        !labels
            .iter()
            .any(|(v, _)| v == "同步全部" || v == "重试本课")
    );
    click(&mut app, &ctx, "返回清单");
    demo::sync(&mut app.repo, &demo::Scenario::Partial).unwrap();
    drop(app);
    let mut app = Dashboard::open(&ctx, &db, false).unwrap();
    click(&mut app, &ctx, "同步收件箱");
    let labels = frame(&mut app, &ctx, vec![]);
    for label in [
        "计算机网络",
        "进程调度互评",
        "重试失败课程",
        "同步全部",
        "自动同步未开启",
    ] {
        assert!(labels.iter().any(|(v, _)| v == label), "missing {label}");
    }
    assert!(!dir.path().join("webview-profile-pta").exists());
}
#[test]
fn unchanged_display_time_keeps_subminute_precision() {
    let t = Task::manual(
        Draft {
            platform_id: "pta".into(),
            title: "test".into(),
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some("2027-01-02T10:11:12.1234567+08:00".parse().unwrap()),
            ..Default::default()
        },
        Utc::now(),
    )
    .unwrap();
    let editor = Editor::new(Some(&t), "");
    assert_eq!(editor.draft().unwrap().deadline_utc, t.deadline_utc);
}
#[test]
fn dpapi_link_survives_restart_and_bad_cipher_is_kept() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("private.db");
    #[cfg(target_os = "linux")]
    system::initialize(&path).unwrap();
    let now = Utc::now();
    let address = "https://pintia.cn/problem-sets/123/exam/overview";
    let mut repo = Repository::open(&path).unwrap();
    let t = app::save(
        &mut repo,
        &system::Local,
        None,
        Draft {
            platform_id: "pta".into(),
            title: "测试链接".into(),
            ..Default::default()
        },
        Address::Set(address),
        now,
    )
    .unwrap();
    drop(repo);
    let mut repo = Repository::open(&path).unwrap();
    assert_eq!(
        app::read_link(&repo, &system::Local, &t)
            .unwrap()
            .as_deref(),
        Some(address)
    );
    let bytes = std::fs::read(&path).unwrap();
    assert!(
        !bytes
            .windows(address.len())
            .any(|s| s == address.as_bytes())
    );
    let broken = repo
        .change_with_link(
            &t.id,
            1,
            Change::Edit(Draft::from(&t)),
            study_task_store::LinkEdit::Replace(vec![42, 55]),
            now,
        )
        .unwrap();
    assert!(app::read_link(&repo, &system::Local, &broken).is_err());
    let next = app::save(
        &mut repo,
        &system::Local,
        Some(&broken),
        Draft::from(&broken),
        Address::Keep,
        now,
    )
    .unwrap();
    assert_eq!(repo.link(&next).unwrap(), Some(vec![42, 55]));
}
#[test]
fn platform_management_reaches_all_sites_from_an_empty_database_offline() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("preview.db");
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, &db, false).unwrap();
    click(&mut app, &ctx, "平台管理");
    assert!(app.panel.portals.open);
    for _ in 0..3 {
        frame(&mut app, &ctx, vec![]);
    }
    for &id in study_task_store::PORTALS {
        let labels = frame(&mut app, &ctx, vec![]);
        assert!(labels.iter().any(|(s, _)| s == platform_name(id)), "{id}");
        click(&mut app, &ctx, platform_name(id));
        assert!(!app.repo.portal_selection(id).unwrap().automatic);
    }
    assert!(!dir.path().join("sync-profiles").exists());
    assert!(app.repo.list().unwrap().is_empty());
}

#[test]
fn panel_opens_without_creating_login_environment() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("preview.db");
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, &db, false).unwrap();
    click(&mut app, &ctx, "PTA 登录与同步");
    assert!(app.panel.open);
    frame(&mut app, &ctx, vec![]);
    assert!(
        frame(&mut app, &ctx, vec![])
            .iter()
            .any(|x| x.0 == "官网登录")
    );
    assert!(!dir.path().join("webview-profile-pta").exists());
}
#[test]
#[cfg(windows)]
#[ignore = "manual local Windows shell smoke"]
fn shell_smoke() {
    let mut n = system::Notifier::default();
    assert!(n.send("学习任务中心 · Rust 预览", "本地通知测试"));
    std::thread::sleep(Duration::from_secs(2));
}

fn demo_dashboard(ctx: &egui::Context) -> Dashboard {
    Dashboard::open(ctx, Path::new(":memory:"), true).unwrap()
}

fn visible(app: &mut Dashboard, ctx: &egui::Context, label: &str) -> bool {
    frame(app, ctx, vec![]).iter().any(|(s, _)| s == label)
}

#[test]
fn compact_management_keeps_existing_actions_and_confirmation_visible() {
    let ctx = egui::Context::default();
    let mut app = demo_dashboard(&ctx);
    app.filter.search = "整理上周错题".into();
    let size = vec2(1020., 645.);
    let viewport = Rect::from_min_size(Pos2::ZERO, size).shrink(18.);
    let check = |app: &mut Dashboard, names: &[&str]| {
        frame_at(app, &ctx, vec![], size);
        let labels = frame_at(app, &ctx, vec![], size);
        for &name in names {
            assert!(
                labels
                    .iter()
                    .any(|(s, p)| s == name && viewport.contains(*p)),
                "{name}"
            );
        }
        labels
    };
    let press = |app: &mut Dashboard, name: &str| {
        let labels = check(app, &[name]);
        let pos = labels.iter().find(|(s, _)| s == name).unwrap().1;
        frame_at(app, &ctx, vec![Event::PointerMoved(pos)], size);
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame_at(app, &ctx, vec![event], size);
        }
    };
    check(
        &mut app,
        &[
            "＋ 新建任务",
            "编辑",
            "标记完成",
            "删除手动任务",
            "批量管理",
        ],
    );
    press(&mut app, "删除手动任务");
    check(&mut app, &["取消删除", "确认删除"]);
    press(&mut app, "取消删除");
    press(&mut app, "批量管理");
    press(&mut app, "全选当前筛选");
    check(
        &mut app,
        &[
            "退出批量",
            "全选当前筛选",
            "取消选择",
            "批量完成",
            "批量恢复待办",
            "批量设优先级",
        ],
    );
    press(&mut app, "批量完成");
    check(&mut app, &["批量完成 · 1 项", "返回选择", "确认执行"]);
    press(&mut app, "确认执行");
    check(&mut app, &["撤销上次批量", "恢复待办"]);
    press(&mut app, "待办");
    assert!(app.filter.apply(&app.tasks, Utc::now(), &Local).is_empty());
    press(&mut app, "撤销上次批量");
    assert_eq!(app.filter.apply(&app.tasks, Utc::now(), &Local).len(), 1);
}

#[test]
fn bulk_preview_matches_checked_rows_and_undo_is_single_use() {
    let ctx = egui::Context::default();
    let mut app = demo_dashboard(&ctx);
    click(&mut app, &ctx, "PTA");
    click(&mut app, &ctx, "批量管理");
    let titles = ["完成第六周编程练习", "整理上周错题"];
    for title in titles {
        click(&mut app, &ctx, title);
    }
    click(&mut app, &ctx, "批量完成");
    let labels = frame(&mut app, &ctx, vec![]);
    assert!(labels.iter().any(|(s, _)| s == "批量完成 · 2 项"));
    for title in titles {
        assert!(labels.iter().any(|(s, p)| s == title && p.x > 900.));
    }
    let pta = |t: &&Task| t.platform_id == "pta";
    assert!(
        app.tasks
            .iter()
            .filter(pta)
            .all(|t| t.state == State::Pending)
    );
    click(&mut app, &ctx, "返回选择");
    click(&mut app, &ctx, "取消选择");
    assert!(visible(&mut app, &ctx, "已选 0 项"));
    click(&mut app, &ctx, "全选当前筛选");
    click(&mut app, &ctx, "批量完成");
    click(&mut app, &ctx, "确认执行");
    assert!(
        app.tasks
            .iter()
            .filter(pta)
            .all(|t| t.state == State::Completed)
    );
    assert_eq!(app.tasks.iter().filter(|t| !t.active()).count(), 3);
    click(&mut app, &ctx, "撤销上次批量");
    assert!(
        app.tasks
            .iter()
            .filter(pta)
            .all(|t| t.state == State::Pending)
    );
    assert!(!visible(&mut app, &ctx, "撤销上次批量"));
}

#[test]
fn bulk_select_all_includes_offscreen_rows_and_supports_pending_and_priority() {
    let ctx = egui::Context::default();
    let mut app = demo_dashboard(&ctx);
    for i in 0..16 {
        app.repo
            .create(
                Draft {
                    title: format!("分组练习 {i}"),
                    platform_id: "pta".into(),
                    ..Default::default()
                },
                Utc::now(),
            )
            .unwrap();
    }
    app.refresh();
    app.filter.search = "分组练习".into();
    for (action, priority, expected_state) in [
        ("批量完成", None, State::Completed),
        ("批量恢复待办", None, State::Pending),
        ("批量设优先级", Some("P2"), State::Pending),
        ("批量设优先级", Some("自动"), State::Pending),
    ] {
        click(&mut app, &ctx, "批量管理");
        click(&mut app, &ctx, "全选当前筛选");
        assert!(visible(&mut app, &ctx, "已选 16 项"));
        if let Some(level) = priority {
            click(&mut app, &ctx, level);
        }
        click(&mut app, &ctx, action);
        click(&mut app, &ctx, "确认执行");
        for task in &app.tasks {
            if task.title.starts_with("分组练习") {
                assert_eq!(task.state, expected_state);
                assert_eq!(
                    task.priority_override,
                    (priority == Some("P2")).then_some(2)
                );
            } else {
                assert_eq!(task.priority_override, None);
            }
        }
    }
}

#[test]
fn bulk_preview_expires_on_filter_change_sync_or_stale_revision() {
    let ctx = egui::Context::default();
    let mut app = demo_dashboard(&ctx);
    click(&mut app, &ctx, "模拟 PTA 同步");
    for cause in ["filter", "sync", "external"] {
        app.filter.platform = "pta".into();
        click(&mut app, &ctx, "批量管理");
        click(&mut app, &ctx, "全选当前筛选");
        click(&mut app, &ctx, "P2");
        click(&mut app, &ctx, "批量设优先级");
        assert!(visible(&mut app, &ctx, "确认执行"));
        match cause {
            "filter" => click(&mut app, &ctx, "学习通"),
            "sync" => click(&mut app, &ctx, "模拟 PTA 同步"),
            _ => {
                let t = app.tasks.iter().find(|t| t.source == Source::Pta).unwrap();
                app.repo
                    .change(&t.id, t.revision, Change::Edit(Draft::from(t)), Utc::now())
                    .unwrap();
                click(&mut app, &ctx, "确认执行");
                assert!(!app.error.is_empty());
            }
        }
        assert!(!visible(&mut app, &ctx, "确认执行"));
        assert!(!visible(&mut app, &ctx, "撤销上次批量"));
        assert!(app.tasks.iter().all(|t| t.priority_override.is_none()));
    }
}

#[test]
fn bulk_skips_pta_history_and_stale_undo_never_overwrites_an_edit() {
    use study_task_store::{CourseBatch, SyncBatch};
    let ctx = egui::Context::default();
    let mut app = demo_dashboard(&ctx);
    click(&mut app, &ctx, "模拟 PTA 同步");
    let selection = app.repo.selection().unwrap();
    let batch = SyncBatch {
        courses: selection
            .keys
            .iter()
            .map(|key| CourseBatch {
                key: key.clone(),
                membership_complete: true,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let now = Utc::now();
    app.repo.record_pta(&selection, &batch, now, now).unwrap();
    app.refresh();
    click(&mut app, &ctx, "PTA");
    click(&mut app, &ctx, "批量管理");
    assert!(visible(&mut app, &ctx, "已跳过 2 项历史任务"));
    click(&mut app, &ctx, "全选当前筛选");
    click(&mut app, &ctx, "P3");
    click(&mut app, &ctx, "批量设优先级");
    assert!(visible(&mut app, &ctx, "优先级设为 P3 · 2 项"));
    click(&mut app, &ctx, "确认执行");
    let mut manual = app
        .tasks
        .iter()
        .filter(|t| t.platform_id == "pta" && t.source == Source::Manual);
    let first = manual.next().unwrap();
    let second = manual.next().unwrap().id.clone();
    assert_eq!(first.priority_override, Some(3));
    let mut draft = Draft::from(first);
    draft.priority_override = Some(1);
    let updated = app
        .repo
        .change(&first.id, first.revision, Change::Edit(draft), Utc::now())
        .unwrap();
    click(&mut app, &ctx, "撤销上次批量");
    assert!(!app.error.is_empty());
    assert!(!visible(&mut app, &ctx, "撤销上次批量"));
    for t in &app.tasks {
        if t.id == updated.id {
            assert_eq!(t.priority_override, Some(1));
        } else if t.id == second {
            assert_eq!(t.priority_override, Some(3));
        } else {
            assert_eq!(t.priority_override, None);
        }
    }
}

#[test]
fn manual_delete_requires_same_task_and_revision_and_allows_cancel() {
    let ctx = egui::Context::default();
    let mut app = demo_dashboard(&ctx);
    click(&mut app, &ctx, "PTA");
    click(&mut app, &ctx, "删除手动任务");
    let id = app.selected.clone();
    click(&mut app, &ctx, "取消删除");
    assert_eq!(app.repo.list().unwrap().len(), 6);
    click(&mut app, &ctx, "删除手动任务");
    click(&mut app, &ctx, "整理上周错题");
    assert_ne!(app.selected, id);
    assert!(!visible(&mut app, &ctx, "确认删除"));
    click(&mut app, &ctx, "删除手动任务");
    let other = app.selected.clone();
    app.repo
        .change(&other, 1, Change::SetState(State::Completed), Utc::now())
        .unwrap();
    click(&mut app, &ctx, "确认删除");
    assert_eq!(app.repo.list().unwrap().len(), 6);
    assert!(!app.error.is_empty());
    click(&mut app, &ctx, "删除手动任务");
    click(&mut app, &ctx, "确认删除");
    let tasks = app.repo.list().unwrap();
    assert_eq!(tasks.len(), 5);
    assert!(tasks.iter().any(|t| t.id == id));
    assert!(!tasks.iter().any(|t| t.id == other));
    click(&mut app, &ctx, "模拟 PTA 同步");
    assert!(!visible(&mut app, &ctx, "删除手动任务"));
}

#[test]
fn editing_during_simulated_pta_sync_preserves_draft_and_latest_metadata() {
    let ctx = egui::Context::default();
    let mut app = demo_dashboard(&ctx);
    click(&mut app, &ctx, "模拟 PTA 同步");
    let id = app.selected.clone();
    click(&mut app, &ctx, "编辑");
    app.editor.as_mut().unwrap().fields.notes = "同步中编辑".into();
    click(&mut app, &ctx, "批量管理");
    assert!(!visible(&mut app, &ctx, "全选当前筛选"));
    assert!(!visible(&mut app, &ctx, "删除手动任务"));
    click(&mut app, &ctx, "模拟 PTA 同步");
    let latest = app.tasks.iter().find(|t| t.id == id).unwrap().clone();
    assert_eq!(app.editor.as_ref().unwrap().fields.notes, "同步中编辑");
    click(&mut app, &ctx, "保存任务");
    assert!(app.editor.is_none(), "{}", app.error);
    let saved = app.tasks.iter().find(|t| t.id == id).unwrap();
    assert_eq!(saved.notes, "同步中编辑");
    assert_eq!(saved.revision, latest.revision + 1);
    assert_eq!(saved.deadline_utc, latest.deadline_utc);
    assert_eq!(
        saved.platform_observed_state,
        latest.platform_observed_state
    );
    assert_eq!(saved.overrides & overrides::DEADLINE, 0);
}

#[test]
fn edit_conflict_supports_explicit_keep_reload_and_real_deletion() {
    for choice in ["保留本地改动", "重新载入最新任务", "外部删除"] {
        let ctx = egui::Context::default();
        let mut app = demo_dashboard(&ctx);
        click(&mut app, &ctx, "编辑");
        let editor = app.editor.as_mut().unwrap();
        editor.fields.notes = "本地草稿".into();
        let original = editor.original.as_ref().unwrap();
        let mut draft = Draft::from(original);
        draft.notes = "其他窗口".into();
        draft.title = "同时改名".into();
        let latest = app
            .repo
            .change(
                &original.id,
                original.revision,
                Change::Edit(draft),
                Utc::now(),
            )
            .unwrap();
        click(&mut app, &ctx, "保存任务");
        assert_eq!(app.editor.as_ref().unwrap().fields.notes, "本地草稿");
        assert!(visible(&mut app, &ctx, "保留本地改动"));
        assert!(visible(&mut app, &ctx, "重新载入最新任务"));
        click(&mut app, &ctx, "学习通");
        assert_ne!(app.selected, latest.id);
        if choice == "外部删除" {
            app.repo.delete(&latest.id, latest.revision).unwrap();
            click(&mut app, &ctx, "保留本地改动");
            assert_eq!(app.editor.as_ref().unwrap().fields.notes, "本地草稿");
            assert_eq!(app.repo.list().unwrap().len(), 5);
            assert!(!app.error.is_empty());
        } else {
            click(&mut app, &ctx, choice);
            if choice == "保留本地改动" {
                assert!(app.editor.is_none());
                let t = app.tasks.iter().find(|t| t.id == latest.id).unwrap();
                assert_eq!(t.notes, "本地草稿");
                assert_eq!(t.title, latest.title);
            } else {
                let edit = app.editor.as_ref().unwrap();
                assert_eq!(edit.fields.notes, "其他窗口");
                assert_eq!(edit.fields.title, latest.title);
                assert_eq!(edit.original.as_ref().unwrap().revision, latest.revision);
            }
            assert!(app.error.is_empty());
        }
    }
}

#[test]
fn dashboard_shortcuts_and_timeline_work_at_normal_and_compact_sizes() {
    for size in [vec2(1210., 760.), vec2(1020., 645.)] {
        let ctx = egui::Context::default();
        let mut app = Dashboard::open(&ctx, Path::new(":memory:"), false).unwrap();
        let viewport = Rect::from_min_size(Pos2::ZERO, size);
        let draw = |app: &mut Dashboard| {
            frame_at(app, &ctx, vec![], size);
            frame_at(app, &ctx, vec![], size)
        };
        let locate = |labels: &[(String, Pos2)], name: &str| {
            labels
                .iter()
                .find(|(s, pos)| s == name && viewport.contains(*pos))
                .unwrap_or_else(|| panic!("找不到可见控件 {name}，窗口 {size:?}"))
                .1
        };
        let press = |app: &mut Dashboard, name: &str| {
            let pos = locate(&draw(app), name);
            frame_at(app, &ctx, vec![Event::PointerMoved(pos)], size);
            for pressed in [true, false] {
                let event = Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                frame_at(app, &ctx, vec![event], size);
            }
        };

        let labels = draw(&mut app);
        locate(&labels, "记录第一项学习任务");
        let bulk = locate(&labels, "批量管理");
        let presets = locate(&labels, "常用筛选");
        let quiet = locate(&labels, "安静时段");
        assert!(bulk.x < presets.x && presets.x < quiet.x && quiet.x < size.x - 310.);
        assert!((presets.y - bulk.y).abs() < 5. && (quiet.y - bulk.y).abs() < 5.);
        press(&mut app, "常用筛选");
        locate(&draw(&mut app), "保存当前筛选");
        press(&mut app, "关闭");
        assert!(!draw(&mut app).iter().any(|(s, _)| s == "保存当前筛选"));
        press(&mut app, "安静时段");
        locate(&draw(&mut app), "启用安静时段");
        press(&mut app, "取消");
        assert!(!draw(&mut app).iter().any(|(s, _)| s == "启用安静时段"));
        // Check the underlying combo box still receives clicks after both popups close.
        press(&mut app, "全部时间");
        press(&mut app, "未来 7 天");
        assert!(app.filter.time == TimeFilter::Next7Days);
        press(&mut app, "重置");
        press(&mut app, "＋ 新建任务");
        app.editor.as_mut().unwrap().fields.title = "入口测试".into();
        let no_shortcuts = |app: &mut Dashboard| {
            assert!(
                !draw(app)
                    .iter()
                    .any(|(s, _)| s == "常用筛选" || s == "安静时段")
            );
        };
        no_shortcuts(&mut app);
        press(&mut app, "保存任务");
        assert_eq!(app.tasks.len(), 1);
        locate(&draw(&mut app), "删除手动任务");
        press(&mut app, "变更记录");
        // Let the collapsing header expand before checking its contents.
        for _ in 0..8 {
            frame_at(&mut app, &ctx, vec![], size);
        }
        locate(&draw(&mut app), "本地时间 · 最新在前");
        press(&mut app, "变更记录");
        press(&mut app, "批量管理");
        no_shortcuts(&mut app);
        press(&mut app, "退出批量");
        app.repo
            .save_filter("查看全部", &Filter::default())
            .unwrap();
        app.filter.search = "无匹配".into();
        press(&mut app, "常用筛选");
        press(&mut app, "应用");
        assert!(app.filter.search.is_empty());
        locate(&draw(&mut app), "入口测试");

        let mut demo = demo_dashboard(&ctx);
        demo.filter.search = "无匹配".into();
        let labels = draw(&mut demo);
        locate(&labels, "常用筛选");
        assert!(!labels.iter().any(|(s, _)| s == "安静时段"));
        press(&mut demo, "清除筛选");
        assert!(demo.filter.search.is_empty());
    }
}

#[test]
fn study_button_opens_the_current_task_and_demo_confirmation_is_one_shot() {
    let dir = tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, &dir.path().join("preview.db"), true).unwrap();
    click(&mut app, &ctx, "学习助手");
    click(&mut app, &ctx, "离线试用");
    let until = Instant::now() + Duration::from_secs(25);
    let wait_text = |app: &mut Dashboard, text: &str| {
        loop {
            let labels = frame(app, &ctx, vec![]);
            if labels.iter().any(|(name, _)| name.contains(text)) {
                break;
            }
            assert!(Instant::now() < until, "missing study state {text}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    wait_text(&mut app, "离线示例就绪");
    click(&mut app, &ctx, "读题与匹配");
    wait_text(&mut app, "已生成预览");
    click(&mut app, &ctx, "自动作答");
    wait_text(&mut app, "已填写全部");
    click(&mut app, &ctx, "自动作答并提交…");
    click(&mut app, &ctx, "确认本次提交");
    wait_text(&mut app, "示例页已确认提交");
    let labels = frame(&mut app, &ctx, vec![]);
    assert!(!labels.iter().any(|(name, _)| name == "确认本次提交"));
    click(&mut app, &ctx, "关闭窗口");
    wait_text(&mut app, "学习窗口已关闭");
    assert!(
        app.tasks
            .iter()
            .all(|task| app.repo.study_progress(task).unwrap().is_none())
    );
    assert!(!dir.path().join("preview.db").exists());
}

#[test]
fn dashboard_quick_demo_fills_four_answers_without_submitting_or_saving() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("preview.db");
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, &db, true).unwrap();
    let tasks = app.repo.list().unwrap();
    let task = tasks.iter().find(|t| t.title == "整理上周错题").unwrap();
    click(&mut app, &ctx, "PTA");
    click(&mut app, &ctx, &task.title);
    assert!(app.selected == task.id && task.active());

    let size = vec2(1020., 645.);
    let viewport = Rect::from_min_size(Pos2::ZERO, size);
    frame_at(&mut app, &ctx, vec![], size);
    let labels = frame_at(&mut app, &ctx, vec![], size);
    for control in ["一键试答", "学习助手", "编辑"] {
        assert!(
            labels
                .iter()
                .any(|(s, p)| s == control && viewport.contains(*p)),
            "窄屏未显示 {control}"
        );
    }
    assert!(
        !labels
            .iter()
            .any(|(s, _)| s == "一键作答" || s == "关闭窗口")
    );

    let wait_text = |app: &mut Dashboard, text: &str| {
        let until = Instant::now() + Duration::from_secs(25);
        loop {
            let labels = frame(app, &ctx, vec![]);
            assert!(app.error.is_empty(), "一键试答出现错误");
            for forbidden in [
                "确认本次提交",
                "自动作答并提交到",
                "已请求提交",
                "已发出提交",
                "示例页已确认提交",
                "提交结果未知",
            ] {
                assert!(
                    !labels.iter().any(|(s, _)| s.contains(forbidden)),
                    "一键试答不应出现 {forbidden}"
                );
            }
            if labels.iter().any(|(s, _)| s.contains(text)) {
                break labels;
            }
            assert!(Instant::now() < until, "未等到学习状态 {text}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let check_data = |app: &mut Dashboard| {
        assert!(app.selected == task.id);
        assert!(app.tasks == tasks && app.repo.list().unwrap() == tasks);
        assert!(app.repo.study_bank().unwrap().is_none());
        assert!(
            tasks
                .iter()
                .all(|t| app.repo.study_progress(t).unwrap().is_none())
        );
        assert!(!db.exists());
    };

    click(&mut app, &ctx, "一键试答");
    let labels = wait_text(&mut app, "已填写");
    let heading = format!("{}  ·  {}", platform_name(&task.platform_id), task.title);
    assert!(labels.iter().any(|(s, _)| s == &heading));
    assert!(labels.iter().any(|(s, _)| s == "离线示例页"));
    assert_eq!(labels.iter().filter(|(s, _)| s.contains(" → ")).count(), 4);
    check_data(&mut app);

    click(&mut app, &ctx, "关闭窗口");
    let labels = wait_text(&mut app, "学习窗口已关闭");
    assert!(
        !labels
            .iter()
            .any(|(s, _)| s == "离线示例页" || s.contains(" → "))
    );
    assert!(labels.iter().any(|(s, _)| s == "一键试答"));
    click(&mut app, &ctx, "编辑");
    assert!(app.editor.is_some());
    check_data(&mut app);
}
