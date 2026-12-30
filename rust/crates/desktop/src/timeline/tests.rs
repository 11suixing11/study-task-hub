use super::*;
use egui::{Event, Pos2, RawInput, Rect, vec2};
use std::{cell::Cell, collections::HashMap};

type Labels = HashMap<String, Rect>;

#[derive(Default)]
struct Window {
    ctx: egui::Context,
    time: Cell<f64>,
}

impl Window {
    fn frame(&self, events: Vec<Event>, mut draw: impl FnMut(&mut Ui)) -> Labels {
        // Advance once per input frame, even if egui runs multiple layout passes.
        const STEP: f32 = 1. / 30.;
        self.time.set(self.time.get() + f64::from(STEP));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1020., 645.));
        let input = RawInput {
            screen_rect: Some(screen),
            time: Some(self.time.get()),
            predicted_dt: STEP,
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
                    egui::ScrollArea::vertical().show(ui, &mut draw);
                });
        });
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                let rect = Rect::from_min_size(text.pos, text.galley.size());
                let visible = shape.clip_rect.intersect(screen);
                visible
                    .contains_rect(rect)
                    .then(|| (text.galley.text().to_owned(), rect))
            })
            .collect()
    }

    fn click(
        &self,
        label: &str,
        mut draw: impl FnMut(&mut Ui),
        ready: impl Fn(&Labels) -> bool,
    ) -> Labels {
        self.frame(vec![], &mut draw);
        let labels = self.frame(vec![], &mut draw);
        let pos = labels
            .get(label)
            .unwrap_or_else(|| panic!("控件不可见 {label}"))
            .center();
        self.frame(vec![Event::PointerMoved(pos)], &mut draw);
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![event], &mut draw);
        }
        // Loading can finish while the body is still clipped. Keep the original
        // nine frames of cache coverage and allow up to one simulated second
        // for two consecutive fully visible, stable frames. Never replay a click.
        let mut previous = Labels::new();
        for frame in 1..=30 {
            let current = self.frame(vec![], &mut draw);
            if frame >= 9 && current == previous && ready(&current) {
                return current;
            }
            previous = current;
        }
        panic!("点击 {label} 后界面未稳定，可见文字 {:?}", previous.keys());
    }
}

fn collapsed(labels: &Labels) -> bool {
    labels.contains_key("变更记录") && !labels.contains_key("重试") && !labels.contains_key("刷新")
}

fn draft(title: &str) -> Draft {
    Draft {
        title: title.into(),
        platform_id: "pta".into(),
        ..Default::default()
    }
}

fn local_time(task: &Task) -> String {
    task.updated_at_utc
        .with_timezone(&Local)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

#[test]
fn switching_equal_revisions_and_editing_an_open_task_shows_only_its_history() {
    let mut repo = Repository::open(":memory:").unwrap();
    let now = "2028-02-28T23:50:05Z".parse().unwrap();
    let a = repo.create(draft("任务甲"), now).unwrap();
    let b = repo
        .create(draft("任务乙"), now + TimeDelta::days(1))
        .unwrap();
    assert_eq!(a.revision, b.revision);
    let window = Window::default();
    let mut selected = 0;
    let mut draw = |ui: &mut Ui| {
        let tasks = [&a, &b];
        for (index, task) in tasks.into_iter().enumerate() {
            if view::row(ui, task, index == selected, now) {
                selected = index;
            }
        }
        show(ui, &repo, tasks[selected]);
    };
    let manual = |labels: &Labels| labels.contains_key("手动");
    let first = window.click("变更记录", &mut draw, manual);
    assert!(first.contains_key("手动"));
    assert!(first.contains_key(&local_time(&a)));
    let switched = window.click("任务乙", &mut draw, collapsed);
    assert!(!switched.contains_key("手动"));
    assert!(!switched.contains_key(&local_time(&a)));
    let second = window.click("变更记录", &mut draw, manual);
    assert!(second.contains_key(&local_time(&b)));
    assert!(!second.contains_key(&local_time(&a)));
    let back = window.click("任务甲", draw, manual);
    assert!(back.contains_key(&local_time(&a)));
    assert!(!back.contains_key(&local_time(&b)));

    let updated = repo
        .change(
            &a.id,
            a.revision,
            Change::SetState(State::Completed),
            now + TimeDelta::days(2),
        )
        .unwrap();
    let expected = repo.timeline(&a.id).unwrap();
    assert_eq!(expected[0].revision, updated.revision);
    let labels = window.frame(vec![], |ui| show(ui, &repo, &updated));
    assert!(labels.contains_key(&expected[0].summary));
    assert!(labels[&local_time(&updated)].top() < labels[&local_time(&a)].top());
    assert!(!labels.contains_key(&local_time(&b)));
}

#[test]
fn collapsed_is_lazy_and_only_retry_or_refresh_reloads_the_same_revision() {
    let now = "2028-02-29T12:30:55Z".parse().unwrap();
    let mut task = Task::manual(draft("练习"), now).unwrap();
    task.revision = 4;
    let reads = Cell::new(0);
    let long = "截止时间已调整，进度已更新，原有的手动设置已保留。".repeat(3);
    let draw = |ui: &mut Ui| {
        show_with(ui, &task, |id| {
            assert_eq!(id, task.id);
            reads.set(reads.get() + 1);
            match reads.get() {
                1 => Err(StoreError::InvalidData),
                2 => Ok(vec![]),
                3 => Ok(vec![
                    TaskEvent {
                        revision: 4,
                        at: now,
                        origin: EventOrigin::Sync,
                        summary: long.clone(),
                    },
                    TaskEvent {
                        revision: 3,
                        at: now - TimeDelta::minutes(1),
                        origin: EventOrigin::Undo,
                        summary: "恢复为待办".into(),
                    },
                    TaskEvent {
                        revision: 2,
                        at: now - TimeDelta::minutes(2),
                        origin: EventOrigin::Batch,
                        summary: "标记完成".into(),
                    },
                ]),
                _ => panic!("同一修订重复读取"),
            }
        });
    };
    let window = Window::default();
    window.frame(vec![], draw);
    let closed = window.frame(vec![], draw);
    assert!(closed.contains_key("变更记录"));
    assert_eq!(reads.get(), 0);
    let failed = window.click("变更记录", draw, |labels| {
        labels.contains_key("变更记录读取失败") && labels.contains_key("重试")
    });
    assert_eq!(reads.get(), 1);
    assert!(failed.contains_key("变更记录读取失败"));
    assert!(!failed.contains_key("暂无变更记录"));
    let empty = window.click("重试", draw, |labels| {
        labels.contains_key("记录从功能启用后开始积累。")
    });
    assert_eq!(reads.get(), 2);
    assert!(empty.contains_key("暂无变更记录"));
    assert!(empty.contains_key("记录从功能启用后开始积累。"));
    assert!(!empty.contains_key("重试"));
    let full_history = |labels: &Labels| labels.contains_key("标记完成");
    let loaded = window.click("刷新", draw, full_history);
    assert_eq!(reads.get(), 3);
    assert!(loaded["官网同步"].top() < loaded["撤销"].top());
    assert!(loaded["撤销"].top() < loaded["批量"].top());
    assert!(loaded[&long].width() <= 270.);
    assert!(loaded[&long].height() > loaded["恢复为待办"].height());
    let closed = window.click("变更记录", draw, collapsed);
    assert!(!closed.contains_key("官网同步"));
    let reopened = window.click("变更记录", draw, full_history);
    assert!(reopened.contains_key("官网同步"));
    assert_eq!(reads.get(), 3);
}
