use super::*;
use egui::{Event, Pos2, RawInput, Rect, vec2};

fn fixture() -> (Repository, Panel) {
    let mut repo = Repository::open(":memory:").unwrap();
    repo.create(
        Draft {
            title: "手动复习".into(),
            platform_id: "pta".into(),
            course_name: "计算机网络".into(),
            ..Default::default()
        },
        Utc::now(),
    )
    .unwrap();
    let mut selection = repo.selection().unwrap();
    selection.keys.insert("network".into());
    selection.automatic = true;
    repo.select_pta(&selection, Utc::now()).unwrap();
    let panel = Panel::new(Path::new("fixture.db"), &repo).unwrap();
    (repo, panel)
}

fn apply(panel: &mut Panel, repo: &mut Repository, job: Job, report: Report) {
    let (_, rx) = mpsc::channel();
    let work = Work {
        job,
        sel: panel.inbox.selection.clone(),
        retry: None,
        stop: Arc::new(AtomicBool::new(false)),
        rx,
        start: Utc::now(),
    };
    panel.apply(repo, &work, report).unwrap();
}

fn catalog() -> BTreeMap<String, String> {
    [
        ("network".into(), "计算机网络".into()),
        ("rust-1".into(), "Rust 入门".into()),
        ("rust-2".into(), "RUST 实践".into()),
    ]
    .into()
}

#[test]
fn course_search_matches_names_and_preserves_distinct_keys() {
    let mut courses = catalog();
    courses.insert("another".into(), "Rust 入门".into());
    let results = matching_courses(&courses, "  rUsT 入  ");
    assert_eq!(results, [("another", "Rust 入门"), ("rust-1", "Rust 入门")]);
    assert_eq!(
        matching_courses(&courses, "网络"),
        [("network", "计算机网络")]
    );
    assert_eq!(matching_courses(&courses, "   ").len(), courses.len());
    assert!(matching_courses(&courses, "rust-2").is_empty());
}

#[test]
fn filtered_save_keeps_hidden_courses_and_rejects_stale_revision() {
    let (mut repo, mut panel) = fixture();
    let manual = repo.list().unwrap();
    let initial = repo.selection().unwrap();
    panel.replace_catalog(Some(catalog()));
    panel.course_search = "Rust".into();
    panel.checks.insert("rust-1".into());
    panel
        .save_settings(&mut repo, true, initial.automatic)
        .unwrap();
    let mut saved = repo.selection().unwrap();
    assert_eq!(saved.revision, initial.revision + 1);
    assert!(saved.automatic && panel.ready());
    assert_eq!(
        saved.keys,
        BTreeSet::from(["network".to_owned(), "rust-1".to_owned()])
    );

    saved.keys.remove("network");
    let newer = repo.select_pta(&saved, Utc::now()).unwrap();
    panel.checks.insert("rust-2".into());
    assert!(matches!(
        panel.save_settings(&mut repo, true, initial.automatic),
        Err(StoreError::Conflict)
    ));
    assert!(repo.selection().unwrap() == newer);
    assert!(repo.list().unwrap() == manual);
    panel.reload(&repo).unwrap();
    assert_eq!(panel.checks, newer.keys);
}

#[test]
fn sync_preserves_drafts_only_for_the_same_catalog() {
    let (mut repo, mut panel) = fixture();
    panel.replace_catalog(Some(catalog()));
    panel.course_search = "Rust".into();
    panel.checks = ["rust-1".into()].into();
    let saved = repo.selection().unwrap();
    let next = panel.next;
    let sync = |classes| Report {
        catalog: Some(classes),
        batch: SyncBatch {
            issue: Some(pta::NETWORK),
            ..Default::default()
        },
    };
    apply(&mut panel, &mut repo, Job::Sync, sync(catalog()));
    assert_eq!(panel.course_search, "Rust");
    assert_eq!(panel.checks, BTreeSet::from(["rust-1".to_owned()]));
    assert!(!panel.ready());
    let mut changed = catalog();
    changed.remove("rust-2");
    apply(&mut panel, &mut repo, Job::Sync, sync(changed));
    assert!(panel.course_search.is_empty());
    assert_eq!(panel.checks, saved.keys);
    assert!(panel.ready());
    assert_eq!(panel.next, next);
    assert!(repo.selection().unwrap() == saved);
}

#[test]
fn expired_login_discards_pending_edits_and_keeps_saved_courses() {
    let (mut repo, mut panel) = fixture();
    let saved = repo.selection().unwrap();
    panel.replace_catalog(Some(catalog()));
    panel.course_search = "入门".into();
    panel.checks.insert("rust-1".into());
    let expired = Report {
        batch: SyncBatch {
            issue: Some(pta::LOGIN),
            ..Default::default()
        },
        catalog: None,
    };
    apply(&mut panel, &mut repo, Job::Sync, expired);
    assert!(panel.catalog.is_none() && panel.course_search.is_empty());
    assert!(!panel.inbox.selection.automatic);
    assert_eq!(repo.selection().unwrap().keys, saved.keys);
    panel.replace_catalog(Some(catalog()));
    assert_eq!(panel.checks, saved.keys);
}

#[test]
fn account_change_and_clear_drop_search_and_checks_but_keep_manual_tasks() {
    let (mut repo, mut panel) = fixture();
    let saved = repo.selection().unwrap();
    panel.replace_catalog(Some(catalog()));
    panel.course_search = "网络".into();
    panel.checks.insert("rust-2".into());
    let other = Report {
        catalog: Some([("new-key".into(), "计算机网络".into())].into()),
        ..Default::default()
    };
    apply(&mut panel, &mut repo, Job::Login, other);
    assert!(panel.course_search.is_empty() && panel.checks.is_empty());
    assert!(!panel.ready());
    assert!(repo.selection().unwrap() == saved);

    panel.course_search = "计算机".into();
    panel.checks.insert("new-key".into());
    apply(&mut panel, &mut repo, Job::Clear, Report::default());
    assert!(panel.catalog.is_none());
    assert!(panel.course_search.is_empty() && panel.checks.is_empty());
    let cleared = repo.selection().unwrap();
    assert!(!cleared.automatic && cleared.keys.is_empty());
    assert_eq!(repo.list().unwrap()[0].title, "手动复习");
}

fn frame(
    ctx: &egui::Context,
    panel: &mut Panel,
    repo: &mut Repository,
    events: Vec<Event>,
) -> egui::FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1020., 645.))),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        panel.show(ui.ctx(), repo).unwrap();
    });
    output.textures_delta.clear();
    output
}

fn control(output: &egui::FullOutput, label: &str) -> Option<Pos2> {
    output.shapes.iter().find_map(|s| {
        if let egui::Shape::Text(t) = &s.shape
            && t.galley.text() == label
        {
            let center = t.pos + t.galley.size() * 0.5;
            if s.clip_rect.contains(center)
                && Rect::from_min_size(Pos2::ZERO, vec2(1020., 645.)).contains(center)
            {
                return Some(center);
            }
        }
        None
    })
}

fn click(ctx: &egui::Context, panel: &mut Panel, repo: &mut Repository, label: &str) {
    frame(ctx, panel, repo, vec![]);
    let pos = control(&frame(ctx, panel, repo, vec![]), label)
        .unwrap_or_else(|| panic!("控件不可见：{label}"));
    frame(ctx, panel, repo, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        let event = Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(ctx, panel, repo, vec![event]);
    }
}

#[test]
fn compact_picker_clicks_only_change_matches_until_explicit_save() {
    let (mut repo, mut panel) = fixture();
    let saved = repo.selection().unwrap();
    let ctx = egui::Context::default();
    view::theme(&ctx);
    let mut courses = catalog();
    for i in 3..=12 {
        courses.insert(format!("rust-{i}"), format!("Rust 练习 {i}"));
    }
    panel.replace_catalog(Some(courses));
    panel.status = "12-01 10:00 · 同步完成\n完整 1/1 门 · 本次保存 0 项".into();
    panel.open = true;
    click(&ctx, &mut panel, &mut repo, "搜索课程名称");
    frame(
        &ctx,
        &mut panel,
        &mut repo,
        vec![Event::Text("无结果".into())],
    );
    let output = frame(&ctx, &mut panel, &mut repo, vec![]);
    assert!(control(&output, "已选 1 门 · 匹配 0/13 门").is_some());
    assert!(control(&output, "没有匹配的课程，请修改搜索词。").is_some());
    click(&ctx, &mut panel, &mut repo, "全选匹配项");
    click(&ctx, &mut panel, &mut repo, "取消勾选匹配项");
    assert_eq!(panel.checks, saved.keys);
    click(&ctx, &mut panel, &mut repo, "清空搜索");
    click(&ctx, &mut panel, &mut repo, "搜索课程名称");
    frame(
        &ctx,
        &mut panel,
        &mut repo,
        vec![Event::Text("rUsT".into())],
    );
    let output = frame(&ctx, &mut panel, &mut repo, vec![]);
    for label in ["已选 1 门 · 匹配 12/13 门", "保存选课", "立即同步"] {
        assert!(control(&output, label).is_some(), "{label}");
    }
    assert!(control(&output, "计算机网络").is_none());
    click(&ctx, &mut panel, &mut repo, "全选匹配项");
    assert_eq!(panel.checks.len(), 13);
    assert!(panel.checks.contains("network") && !panel.ready());
    click(&ctx, &mut panel, &mut repo, "取消勾选匹配项");
    assert_eq!(panel.checks, saved.keys);
    assert!(panel.ready());
    click(&ctx, &mut panel, &mut repo, "Rust 入门");
    assert!(panel.checks.contains("rust-1") && panel.checks.contains("network"));
    click(&ctx, &mut panel, &mut repo, "清空搜索");
    assert!(panel.course_search.is_empty());
    assert_eq!(panel.checks.len(), 2);
    click(&ctx, &mut panel, &mut repo, "取消勾选匹配项");
    assert!(panel.checks.is_empty());
    assert!(repo.selection().unwrap() == saved);

    // An empty save exercises the real write path without starting a WebView sync.
    click(&ctx, &mut panel, &mut repo, "保存选课");
    let after = repo.selection().unwrap();
    assert_eq!(after.revision, saved.revision + 1);
    assert!(after.keys.is_empty() && !after.automatic && !panel.busy());
    assert_eq!(repo.list().unwrap()[0].title, "手动复习");
}
