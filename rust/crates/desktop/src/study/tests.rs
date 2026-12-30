use super::*;
use tempfile::tempdir;

fn repository(path: impl AsRef<Path>) -> Repository {
    #[cfg(target_os = "linux")]
    system::initialize(path.as_ref()).unwrap();
    Repository::open(path).unwrap()
}

#[test]
fn assistant_keeps_library_local_and_preview_separate() {
    let mut repo = repository(Path::new(":memory:"));
    crate::populate(&mut repo).unwrap();
    let task = repo.list().unwrap().remove(0);
    let mut a = Assistant::new(Path::new(":memory:"));
    a.select(&mut repo, &task);
    a.controls.bank = "题目 => 答案\n".repeat(6000);
    a.action(&mut repo, Action::Save).unwrap();
    let sealed = repo.study_bank().unwrap().unwrap();
    assert!(!sealed.windows(6).any(|s| s == "答案".as_bytes()));
    a.select(&mut repo, &task);
    assert_eq!(a.controls.bank.len(), "题目 => 答案\n".len() * 6000);
    a.action(&mut repo, Action::Forget).unwrap();
    assert!(repo.study_bank().unwrap().is_none());
    assert!(a.action(&mut repo, Action::Open).is_err());
    assert!(a.action(&mut repo, Action::Submit).is_err());
    assert!(repo.study_progress(&task).unwrap().is_none());
}

#[test]
fn webview_lesson_runs_with_the_desktop_worker_and_never_writes_the_task() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("lesson.db");
    let mut repo = repository(&path);
    crate::populate(&mut repo).unwrap();
    let task = repo.list().unwrap().remove(0);
    let mut a = Assistant::new(&path);
    a.select(&mut repo, &task);
    a.controls.bank = "invalid draft intentionally ignored in demo".into();
    a.action(&mut repo, Action::Demo).unwrap();
    let wait = |a: &mut Assistant, repo: &mut Repository, done: &dyn Fn(&Assistant) -> bool| {
        let until = Instant::now() + Duration::from_secs(18);
        loop {
            a.receive(repo);
            if done(a) {
                break;
            }
            assert!(
                a.session.is_some() && Instant::now() < until,
                "lesson timeout, state {} / {}",
                a.status,
                a.media
            );
            std::thread::sleep(Duration::from_millis(65));
        }
    };
    wait(&mut a, &mut repo, &|a| !a.busy);
    a.action(&mut repo, Action::Scan).unwrap();
    wait(&mut a, &mut repo, &|a| !a.busy);
    assert_eq!(a.review.len(), 4, "{}", a.status);
    assert!(a.can_submit && a.controls.gaps.is_empty() && !a.submitted);
    a.action(&mut repo, Action::Submit).unwrap();
    wait(&mut a, &mut repo, &|a| a.status.contains("已确认"));
    assert!(a.submitted && a.status.contains("已确认"), "{}", a.status);
    assert!(a.action(&mut repo, Action::Submit).is_err());
    a.controls.rate = 2.;
    a.controls.next = true;
    a.action(&mut repo, Action::Play).unwrap();
    wait(&mut a, &mut repo, &|a| a.media.contains("正在播放"));
    a.action(&mut repo, Action::Pause).unwrap();
    wait(&mut a, &mut repo, &|a| a.media.contains("已暂停"));
    a.action(&mut repo, Action::Play).unwrap();
    wait(&mut a, &mut repo, &|a| a.media.contains("下一章"));
    wait(&mut a, &mut repo, &|a| a.media.contains("正在播放"));
    wait(&mut a, &mut repo, &|a| a.media.contains("播放已结束"));
    a.action(&mut repo, Action::Close).unwrap();
    assert!(repo.study_progress(&task).unwrap().is_none());
    assert!(repo.study_bank().unwrap().is_none());
    assert!(repo.list().unwrap()[0] == task);
}

#[test]
fn webview_demo_auto_fills_once_without_submitting_or_replacing_the_draft() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("assist.db");
    let mut repo = repository(&path);
    crate::populate(&mut repo).unwrap();
    let task = repo.list().unwrap().remove(0);
    let mut a = Assistant::new(&path);
    a.select(&mut repo, &task);
    a.controls.bank = "合成旧题 => 保留".into();
    a.action(&mut repo, Action::Save).unwrap();
    let stored = repo.study_bank().unwrap().unwrap();
    let draft = "合成草稿题 => 暂存项";
    a.controls.bank = draft.into();
    assert!(!a.controls.auto_fill);
    a.controls.auto_fill = true;

    for first_open in [true, false] {
        a.action(&mut repo, Action::Demo).unwrap();
        assert!(!a.controls.auto_fill);

        // 原样转发真实窗口的命令和事件，直接核对填写数及是否有额外命令。
        let session = a.session.as_mut().unwrap();
        let (tx, commands) = mpsc::channel();
        let to_worker = std::mem::replace(&mut session.tx, tx);
        let (events, rx) = mpsc::channel();
        let from_worker = std::mem::replace(&mut session.rx, rx);
        let next = || from_worker.recv_timeout(Duration::from_secs(30)).unwrap();
        let ready = next();
        assert!(matches!(ready, Event::Ready));
        events.send(ready).unwrap();
        a.receive(&mut repo);

        if first_open {
            let cmd = commands.try_recv().unwrap();
            assert!(matches!(&cmd, Command::Quiz("assist", bank) if bank == EXAMPLE));
            to_worker.send(cmd).unwrap();
            let result = next();
            assert!(matches!(
                result,
                Event::Quiz {
                    total: 4,
                    filled: 4,
                    sent: false,
                    confirmed: false,
                    ..
                }
            ));
            events.send(result).unwrap();
            a.receive(&mut repo);
            assert_eq!(a.review.len(), 4);
            assert!(a.can_submit && a.controls.gaps.is_empty());
        } else {
            assert!(a.review.is_empty() && !a.can_submit);
        }
        assert!(matches!(
            commands.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        assert!(!a.busy && !a.submitted && !a.controls.auto_fill);
        assert!(a.action(&mut repo, Action::Save).is_err());
        assert!(a.action(&mut repo, Action::Forget).is_err());
        assert!(a.controls.bank == draft);
        a.action(&mut repo, Action::Close).unwrap();
        // Close 只请求停止。等待窗口释放后再复用同一临时配置目录。
        drop(to_worker);
        assert!(matches!(
            from_worker.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected) | Ok(Event::Error(_))
        ));
        assert!(a.controls.bank == draft);
        assert!(repo.study_progress(&task).unwrap().is_none());
        assert!(repo.study_bank().unwrap().unwrap() == stored);
    }
    assert!(repo.list().unwrap()[0] == task);
}

#[test]
fn webview_refills_the_same_demo_page_from_partial_matches() {
    let folder = tempdir().unwrap();
    let session = Session::launch(folder.path().join("demo"), "demo".into(), None).unwrap();
    let next = || session.rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(matches!(next(), Event::Ready));

    let quiz = |op: &'static str, text: &str, expected: (u32, u32, bool)| {
        session.tx.send(Command::Quiz(op, text.to_owned())).unwrap();
        let Event::Quiz {
            total,
            filled,
            can_submit,
            sent,
            confirmed,
            gaps,
            ..
        } = next()
        else {
            panic!("{op} 未返回答题结果");
        };
        assert_eq!((total, filled, can_submit), expected);
        assert!(!sent && !confirmed);
        gaps
    };

    // 只提供第 1、3 题，让真实页面返回不连续的多选和多空缺题。
    let partial = EXAMPLE.lines().step_by(2).collect::<Vec<_>>().join("\n");
    let missing = quiz("assist", &partial, (4, 2, false));
    let [multi, blanks] = missing.as_slice() else {
        panic!("缺题数量不符");
    };
    assert_eq!((multi.number, blanks.number), (2, 4));
    assert!(multi.question["kind"] == "multi");
    assert!(multi.question["options"] == json!(["2", "3", "4"]));
    assert!(blanks.question["kind"] == "blanks");
    assert!(blanks.question["options"] == json!([]));
    assert!(blanks.question["slots"] == json!(["第1空", "第2空"]));

    let typed = ["2 | 4".into(), "周一 | 周二".into()];
    let draft = gaps::extend_draft(&partial, &missing, &typed).unwrap();
    let remaining = quiz("refill", &draft, (4, 4, true));
    assert!(remaining.is_empty());

    session.stop.store(true, Ordering::Release);
    assert!(matches!(
        session.rx.recv_timeout(Duration::from_secs(10)),
        Err(mpsc::RecvTimeoutError::Disconnected) | Ok(Event::Error(_))
    ));
}

#[test]
fn zero_matches_refill_only_the_draft_until_explicit_save() {
    let path = Path::new(":memory:");
    let mut repo = repository(path);
    crate::populate(&mut repo).unwrap();
    let task = repo.list().unwrap().remove(0);
    let mut a = Assistant::new(path);
    a.select(&mut repo, &task);
    a.controls.bank = "合成旧题 => 保留".into();
    a.action(&mut repo, Action::Save).unwrap();
    let stored = repo.study_bank().unwrap().unwrap();
    a.controls.bank.push_str("\n合成草稿题 => 草稿项");
    let draft = a.controls.bank.clone();
    let (events, commands) = mock_session(&mut a);
    a.action(&mut repo, Action::Scan).unwrap();
    assert!(matches!(commands.try_recv(), Ok(Command::Quiz("scan", text)) if text == draft));

    let missing = synthetic_gaps();
    let questions = missing.each_ref().map(|gap| gap.question.clone());
    let solve = |text: &str| bank::Bank::parse(text).unwrap().solve(&questions);
    assert!(solve(&draft).iter().all(Option::is_none));
    events.send(preview(&missing, 0, false)).unwrap();
    a.receive(&mut repo);
    assert_eq!(a.review.len(), 2);
    assert!(a.controls.gaps == missing && a.controls.typed == ["", ""]);
    assert!(!a.can_submit && !a.submitted);
    assert!(a.action(&mut repo, Action::Submit).is_err());
    assert!(repo.study_progress(&task).unwrap().is_none());

    // 多选必须使用原选项。无效输入不能改草稿或发送任何命令。
    a.controls.typed[0] = "A | C".into();
    assert!(a.action(&mut repo, Action::Supplement).is_err());
    assert!(a.controls.bank == draft);
    assert!(matches!(
        commands.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));

    let refill = |a: &mut Assistant, repo: &mut Repository, values: &[&str]| {
        a.controls.typed[0] = values.join(" | ");
        a.action(repo, Action::Supplement).unwrap();
        assert!(matches!(
            commands.try_recv(),
            Ok(Command::Quiz("refill", text)) if text == a.controls.bank
        ));
        assert!(a.busy && !a.can_submit && !a.submitted);
        assert!(a.action(repo, Action::Submit).is_err());
        assert!(matches!(
            commands.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        assert!(repo.study_bank().unwrap().unwrap() == stored);
    };
    let choices = ["圆点", "三角"];
    refill(&mut a, &mut repo, &choices);
    let partial = a.controls.bank.clone();
    let answers = solve(&partial);
    assert!(partial.starts_with(&draft));
    assert!(answers[0].as_ref().unwrap() == &choices);
    assert!(answers[1].is_none());

    // 原第 2 题现在是唯一的输入行，重复值也须保留原顺序。
    events.send(preview(&missing[1..], 1, false)).unwrap();
    a.receive(&mut repo);
    assert!(a.controls.gaps == missing[1..] && a.controls.typed == [""]);
    assert!(!a.can_submit && !a.submitted);
    assert!(a.action(&mut repo, Action::Submit).is_err());
    let ordered = ["左", "左", "右"];
    refill(&mut a, &mut repo, &ordered);
    let completed = a.controls.bank.clone();
    assert!(completed.starts_with(&partial) && completed.contains("[填空]"));
    let updated = solve(&completed);
    assert!(updated[0] == answers[0]);
    assert!(updated[1].as_ref().unwrap() == &ordered);

    events.send(preview(&[], 2, true)).unwrap();
    a.receive(&mut repo);
    assert!(a.controls.gaps.is_empty() && a.controls.typed.is_empty());
    assert!(a.can_submit && !a.busy && !a.submitted);
    assert!(matches!(
        commands.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    let progress = repo.study_progress(&task).unwrap().unwrap();
    assert_eq!((progress.filled, progress.total), (2, 2));
    assert!(!progress.sent && !progress.confirmed);

    // 重新读题失败后，不能沿用刚才全匹配的预览提交。
    a.action(&mut repo, Action::Scan).unwrap();
    assert!(matches!(commands.try_recv(), Ok(Command::Quiz("scan", _))));
    events.send(Event::Error("页面已变化")).unwrap();
    a.receive(&mut repo);
    assert!(!a.can_submit && a.review.is_empty());
    assert!(a.action(&mut repo, Action::Submit).is_err());
    assert!(matches!(
        commands.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    assert!(repo.study_bank().unwrap().unwrap() == stored);
    a.action(&mut repo, Action::Save).unwrap();
    a.select(&mut repo, &task);
    assert!(a.controls.bank == completed);
}

fn mock_session(a: &mut Assistant) -> (mpsc::Sender<Event>, mpsc::Receiver<Command>) {
    let (tx, commands) = mpsc::channel();
    let (events, rx) = mpsc::channel();
    a.session = Some(Session {
        tx,
        rx,
        stop: Arc::default(),
        demo: false,
    });
    (events, commands)
}

fn synthetic_gaps() -> [gaps::Gap; 2] {
    [
        gaps::Gap {
            number: 1,
            question: json!({
                "stem": "合成多选", "kind": "multi", "options": ["圆点", "方块", "三角"]
            }),
        },
        gaps::Gap {
            number: 2,
            question: json!({
                "stem": "合成多空", "kind": "blanks", "options": [],
                "slots": ["第1空", "第2空", "第3空"]
            }),
        },
    ]
}

fn preview(missing: &[gaps::Gap], filled: u32, can_submit: bool) -> Event {
    Event::Quiz {
        status: "合成预览",
        review: vec!["1. 合成多选".into(), "2. 合成多空".into()],
        gaps: missing.to_vec(),
        complete: true,
        total: 2,
        filled,
        can_submit,
        sent: false,
        confirmed: false,
    }
}

#[test]
fn closing_or_switching_tasks_discards_pending_gap_inputs() {
    let path = Path::new(":memory:");
    let mut repo = repository(path);
    crate::populate(&mut repo).unwrap();
    let tasks = repo.list().unwrap();
    let mut a = Assistant::new(path);
    a.select(&mut repo, &tasks[0]);
    for switch in [false, true] {
        let (events, commands) = mock_session(&mut a);
        // 即使事件误报可以提交，缺题仍应阻止提交。
        events.send(preview(&synthetic_gaps(), 0, true)).unwrap();
        a.receive(&mut repo);
        assert!(!a.can_submit && a.action(&mut repo, Action::Submit).is_err());
        a.controls.typed[0] = "圆点 | 三角".into();
        if switch {
            a.select(&mut repo, &tasks[1]);
        } else {
            a.action(&mut repo, Action::Close).unwrap();
        }
        assert!(a.session.is_none() && !a.busy && !a.can_submit && !a.submitted);
        assert!(a.review.is_empty() && a.controls.gaps.is_empty() && a.controls.typed.is_empty());
        assert!(a.action(&mut repo, Action::Supplement).is_err());
        assert!(a.action(&mut repo, Action::Submit).is_err());
        assert!(events.send(Event::Ready).is_err());
        assert!(matches!(
            commands.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }
    assert!(repo.study_bank().unwrap().is_none());
}

#[test]
fn progress_is_saved_without_drawing_and_exit_flushes_the_last_tick() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("minimized.db");
    let ctx = egui::Context::default();
    let mut app = Dashboard::open(&ctx, &path, false).unwrap();
    crate::populate(&mut app.repo).unwrap();
    app.refresh();
    let task = app.tasks[0].clone();
    app.study.select(&mut app.repo, &task);
    let (events, _commands) = mock_session(&mut app.study);
    let stopped = app.study.session.as_ref().unwrap().stop.clone();
    let play = |position| {
        events
            .send(Event::Media {
                status: "正在播放",
                position,
                duration: 30,
                advanced: false,
            })
            .unwrap()
    };
    play(2);
    app.poll_study(&ctx);
    assert_eq!(app.repo.study_progress(&task).unwrap().unwrap().position, 2);
    play(3);
    app.poll_study(&ctx);
    play(4);
    eframe::App::on_exit(&mut app);
    assert!(stopped.load(Ordering::Acquire));
    drop(app);
    let repo = repository(&path);
    assert_eq!(repo.study_progress(&task).unwrap().unwrap().position, 4);
    assert!(repo.list().unwrap()[0] == task);
}

#[test]
fn recorded_events_reopen_without_overwriting_official_or_task_state() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("track.db");
    let mut repo = repository(&path);
    crate::populate(&mut repo).unwrap();
    let task = repo.list().unwrap().remove(0);
    let mut a = Assistant::new(&path);
    a.select(&mut repo, &task);
    let (events, _commands) = mock_session(&mut a);
    events
        .send(Event::Quiz {
            status: "已发出提交，等待官网确认",
            review: vec![],
            gaps: vec![],
            complete: true,
            total: 3,
            filled: 3,
            can_submit: false,
            sent: true,
            confirmed: false,
        })
        .unwrap();
    events
        .send(Event::Media {
            status: "正在播放",
            position: 5,
            duration: 10,
            advanced: false,
        })
        .unwrap();
    a.receive(&mut repo);
    assert!(!repo.study_progress(&task).unwrap().unwrap().confirmed);
    a.close(&mut repo);
    drop(repo);
    let repo = repository(&path);
    let v = repo.study_progress(&task).unwrap().unwrap();
    assert_eq!((v.filled, v.position, v.duration), (3, 5, 10));
    assert!(summary(&v).contains("待核实"));
    assert!(repo.list().unwrap()[0] == task);
}
