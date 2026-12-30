use super::*;

impl Assistant {
    pub(crate) fn quick(
        &mut self,
        repo: &mut Repository,
        task: &Task,
        demo: bool,
    ) -> Result<(), &'static str> {
        let action = self.prepare_quick(repo, task, demo)?;
        if let Err(message) = self.action(repo, action) {
            // 链接校验或启动失败，不留下占用下次点击的助手或自动填写请求。
            self.close(repo);
            self.task = None;
            self.controls = Controls::default();
            return Err(message);
        }
        Ok(())
    }

    fn prepare_quick(
        &mut self,
        repo: &mut Repository,
        task: &Task,
        demo: bool,
    ) -> Result<Action, &'static str> {
        // select 会关闭窗口并重置草稿。即使还没打开网页，也要保护已选任务。
        if self.task.is_some() || self.session.is_some() {
            return Err("学习助手已打开，请先核对草稿并关闭助手");
        }
        if task.missing_from_platform() {
            return Err("历史任务不能一键作答");
        }
        if !task.active() {
            return Err("已完成或已忽略的任务不能一键作答");
        }
        let pending = |p: &StudyProgress| p.sent && !p.confirmed;
        if pending(&self.progress)
            || repo
                .study_progress(task)
                .map_err(|_| "无法读取学习记录，请重新打开任务")?
                .as_ref()
                .is_some_and(pending)
        {
            return Err("提交已发出，回执待核实，请先到官网核对");
        }
        if !demo
            && repo
                .link(task)
                .map_err(|_| "无法读取任务链接，请重新编辑")?
                .is_none()
        {
            return Err("请先为任务添加官网链接");
        }

        self.select(repo, task);
        self.controls.auto_fill = true;
        Ok(if demo { Action::Demo } else { Action::Open })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use study_task_domain::{Draft, Source, State};
    use study_task_store::{Change, LinkEdit};

    fn fixture() -> (Repository, Task, Assistant) {
        let path = Path::new(":memory:");
        let mut repo = Repository::open(path).unwrap();
        let task = repo
            .create(
                Draft {
                    title: "模拟练习".into(),
                    platform_id: "pta".into(),
                    ..Default::default()
                },
                Utc::now(),
            )
            .unwrap();
        (repo, task, Assistant::new(path))
    }

    #[test]
    fn open_assistant_keeps_its_draft_even_without_a_session() {
        let (mut repo, task, mut a) = fixture();
        a.select(&mut repo, &task);
        a.controls.bank = "未保存的模拟草稿".into();
        let status = a.status.clone();
        for demo in [true, false] {
            let error = a.quick(&mut repo, &task, demo).unwrap_err();
            assert!(error.contains("学习助手已打开"));
            assert!(a.task.as_ref() == Some(&task));
            assert!(a.controls.bank == "未保存的模拟草稿" && !a.controls.auto_fill);
            assert!(a.session.is_none() && a.status == status);
        }
        assert!(repo.study_bank().unwrap().is_none());
    }

    #[test]
    fn inactive_history_and_missing_link_are_rejected_before_selection() {
        let (mut repo, mut task, mut a) = fixture();
        assert!(
            a.quick(&mut repo, &task, false)
                .unwrap_err()
                .contains("链接")
        );
        for state in [State::Completed, State::Ignored] {
            task.state = state;
            for demo in [false, true] {
                assert!(a.quick(&mut repo, &task, demo).is_err());
            }
        }
        task.state = State::Pending;
        task.source = Source::Pta;
        task.metadata.insert("PtaMissing".into(), true.into());
        for demo in [false, true] {
            assert!(
                a.quick(&mut repo, &task, demo)
                    .unwrap_err()
                    .contains("历史")
            );
        }
        assert!(a.task.is_none() && a.session.is_none() && !a.controls.auto_fill);
    }

    #[test]
    fn pending_receipt_blocks_reopening_and_a_bad_link_leaves_no_request() {
        let (mut repo, task, mut a) = fixture();
        a.progress.sent = true;
        assert!(
            a.quick(&mut repo, &task, false)
                .unwrap_err()
                .contains("待核实")
        );
        assert!(a.progress.sent && a.task.is_none());
        a.progress = StudyProgress::default();

        // 损坏的模拟链接可验证 Open 的错误路径，绝不会访问官网。
        let task = repo
            .change_with_link(
                &task.id,
                task.revision,
                Change::Edit(Draft::from(&task)),
                LinkEdit::Replace(vec![42, 55]),
                Utc::now(),
            )
            .unwrap();
        let mut progress = StudyProgress {
            total: 4,
            filled: 4,
            sent: true,
            confirmed: false,
            updated_at: Utc::now().timestamp(),
            ..Default::default()
        };
        repo.save_study_progress(&task, &progress).unwrap();
        let error = a.quick(&mut repo, &task, false).unwrap_err();
        assert!(error.contains("待核实"));
        assert!(a.task.is_none() && a.session.is_none() && !a.controls.auto_fill);
        let record = repo.study_progress(&task).unwrap().unwrap();
        assert!(record.sent && !record.confirmed);

        progress.confirmed = true;
        repo.save_study_progress(&task, &progress).unwrap();
        assert!(
            a.quick(&mut repo, &task, false)
                .unwrap_err()
                .contains("链接")
        );
        assert!(a.task.is_none() && a.session.is_none() && !a.controls.auto_fill);
        assert!(repo.study_progress(&task).unwrap().unwrap().confirmed);
    }

    #[test]
    fn demo_requests_one_fill_for_four_examples_without_submitting() {
        let (mut repo, task, mut a) = fixture();
        let action = a.prepare_quick(&mut repo, &task, true).unwrap();
        assert_eq!(action, Action::Demo);
        assert!(a.task.as_ref() == Some(&task) && a.controls.auto_fill);

        // 用本地通道代替窗口启动，仍由助手处理 Ready 和答题结果。
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        a.session = Some(Session {
            tx,
            rx,
            stop: Arc::default(),
            demo: true,
        });
        a.pending_assist = std::mem::take(&mut a.controls.auto_fill);
        a.busy = true;
        assert!(a.quick(&mut repo, &task, true).is_err());
        events.send(Event::Ready).unwrap();
        events.send(Event::Ready).unwrap();
        a.receive(&mut repo);
        let Command::Quiz("assist", text) = commands.try_recv().unwrap() else {
            panic!("预期收到一次自动填写请求");
        };
        assert!(text == EXAMPLE);
        let bank = bank::Bank::parse(&text).unwrap();
        let mut engine = engine::Engine::default();
        let status = engine
            .run("assist", &bank, |cmd| match cmd["op"].as_str() {
                Some("scan") => Ok(json!({
                    "status": "scanned", "complete": true, "questions": [
                        {"stem":"十进制的 2 + 3 等于几？","kind":"single","options":["4","5","6"]},
                        {"stem":"哪些是偶数？","kind":"multi","options":["2","3","4"]},
                        {"stem":"Rust 的包管理工具叫什么？","kind":"text","options":[]},
                        {"stem":"按顺序填写一周的第一天和第二天（从周一开始）",
                         "kind":"blanks","options":[],"slots":["第1空","第2空"]}
                    ]
                })),
                Some("fill") => Ok(json!({"status":"filled","count":4})),
                _ => panic!("离线试答只允许扫描和填写"),
            })
            .unwrap();
        assert_eq!((engine.filled, engine.total), (4, 4));
        assert!(!engine.sent && !engine.confirmed);
        events
            .send(Event::Quiz {
                status,
                gaps: engine.gaps(),
                complete: engine.complete(),
                can_submit: engine.can_submit(),
                review: engine.review,
                total: engine.total,
                filled: engine.filled,
                sent: engine.sent,
                confirmed: engine.confirmed,
            })
            .unwrap();
        a.receive(&mut repo);
        assert!(a.status.contains("已填写") && a.review.len() == 4);
        assert!(!a.submitted && !a.busy && !a.pending_assist && !a.controls.auto_fill);
        assert!(matches!(
            commands.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        assert!(repo.study_progress(&task).unwrap().is_none());
        assert!(repo.study_bank().unwrap().is_none());
        assert!(repo.list().unwrap()[0] == task);
    }
}
