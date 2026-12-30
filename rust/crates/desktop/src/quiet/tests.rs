use super::{clock, minutes};
use crate::Dashboard;
use eframe::egui::{self, Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};
use std::path::Path;

#[test]
fn local_clock_round_trips_every_minute_and_requires_two_ascii_digits() {
    for value in 0..1440 {
        assert_eq!(minutes(&clock(value)), Some(value));
    }
    for text in [
        "",
        "9:00",
        "09:0",
        "24:00",
        "12:60",
        "+1:20",
        "00:-1",
        "１２:３０",
        "10：00",
        "08:00:00",
        "2028-01-01 08:00",
        " 08:00",
        "08:00 ",
        "ab:cd",
    ] {
        assert_eq!(minutes(text), None, "{text:?}");
    }
}

struct Window {
    ctx: egui::Context,
    app: Dashboard,
}

impl Window {
    fn new(path: impl AsRef<Path>) -> Self {
        Self::open(path.as_ref(), false)
    }

    fn open(path: &Path, demo: bool) -> Self {
        let ctx = egui::Context::default();
        let app = Dashboard::open(&ctx, path, demo).unwrap();
        Self { ctx, app }
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Rect)> {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1020., 645.));
        let input = RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        // Draw the real toolbar and modal without running the background delivery loop.
        let mut output = self.ctx.run_ui(input, |ui| self.app.draw(ui));
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                let rect = Rect::from_min_size(text.pos, text.galley.size());
                if !screen.contains_rect(rect) || !shape.clip_rect.contains(rect.center()) {
                    return None;
                }
                Some((text.galley.text().to_owned(), rect))
            })
            .collect()
    }

    fn locate(&mut self, label: &str) -> Option<Rect> {
        self.frame(vec![]);
        self.frame(vec![])
            .into_iter()
            .find_map(|(text, rect)| (text == label).then_some(rect))
    }

    fn rect(&mut self, label: &str) -> Rect {
        self.locate(label)
            .unwrap_or_else(|| panic!("未找到控件 {label}"))
    }

    fn assert_store_error(&mut self, message: &str) {
        self.rect(message);
        for (text, _) in self.frame(vec![]) {
            assert!(!text.contains("settings") && !text.contains("no such table"));
            assert!(!text.contains("integer overflow"));
        }
    }

    fn click(&mut self, label: &str) {
        let pos = self.rect(label).center();
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
    }

    fn replace(&mut self, current: &str, new: &str) {
        self.click(current);
        let select = |pressed| Event::Key {
            key: Key::A,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers {
                ctrl: true,
                command: true,
                ..Modifiers::NONE
            },
        };
        self.frame(vec![select(true), select(false), Event::Text(new.into())]);
        self.rect(new);
    }
}

#[test]
fn compact_dialog_saves_overnight_hours_reloads_and_disables_independently() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("quiet.db");
    let mut window = Window::new(&path);
    let batch = window.rect("批量管理");
    let button = window.rect("安静时段");
    assert!(button.left() > batch.right() && button.right() <= 710.);
    assert!((button.center().y - batch.center().y).abs() < 1.);
    window.click("安静时段");
    window.rect("22:00");
    window.rect("08:00");
    window.click("启用安静时段");
    window.rect("每天 22:00 起暂停，次日 08:00 起恢复。");
    assert_eq!(window.app.repo.quiet_hours().unwrap(), None);
    window.click("保存");
    assert!(window.locate("取消").is_none());
    assert_eq!(window.app.repo.quiet_hours().unwrap(), Some((1320, 480)));
    assert!(!window.app.repo.notifications().unwrap());

    window.click("安静时段");
    window.replace("22:00", "23:59");
    window.replace("08:00", "00:00");
    window.click("保存");
    window.click("系统通知");
    drop(window);

    let mut window = Window::new(&path);
    assert_eq!(window.app.repo.quiet_hours().unwrap(), Some((1439, 0)));
    assert!(window.app.notify);
    window.click("安静时段");
    window.rect("每天 23:59 起暂停，次日 00:00 起恢复。");
    window.click("启用安静时段");
    assert_eq!(window.app.repo.quiet_hours().unwrap(), Some((1439, 0)));
    window.click("保存");
    assert_eq!(window.app.repo.quiet_hours().unwrap(), None);
    assert!(window.app.repo.notifications().unwrap());
}

#[test]
fn compact_title_privacy_is_independent_of_quiet_hours_and_notifications() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("privacy.db");
    let mut window = Window::new(&path);
    window.click("安静时段");
    window.rect("仅在 系统通知中隐藏标题，清单中的标题照常显示。");
    window.rect("安静时段关闭时也可单独开启此选项。");
    window.click("隐藏任务标题");
    assert!(!window.app.repo.hide_notification_titles().unwrap());
    window.click("保存");
    assert!(window.locate("隐藏任务标题").is_none());
    assert!(window.app.repo.hide_notification_titles().unwrap());
    assert_eq!(window.app.repo.quiet_hours().unwrap(), None);
    assert!(!window.app.repo.notifications().unwrap());
    drop(window);

    let mut window = Window::new(&path);
    window.click("系统通知");
    window.click("安静时段");
    window.click("启用安静时段");
    window.click("保存");
    assert!(window.app.repo.hide_notification_titles().unwrap());
    assert_eq!(window.app.repo.quiet_hours().unwrap(), Some((1320, 480)));

    window.click("安静时段");
    window.click("隐藏任务标题");
    window.click("保存");
    assert!(!window.app.repo.hide_notification_titles().unwrap());
    assert_eq!(window.app.repo.quiet_hours().unwrap(), Some((1320, 480)));
    assert!(window.app.notify);
    assert!(window.app.repo.notifications().unwrap());
}

#[test]
fn demo_does_not_offer_notification_controls() {
    let mut window = Window::open(Path::new(":memory:"), true);
    window.rect("离线示例 · 不发送通知");
    for label in ["系统通知", "安静时段", "隐藏任务标题"] {
        assert!(window.locate(label).is_none(), "{label}");
    }
    assert!(!window.app.notify);
    assert!(!window.app.repo.notifications().unwrap());
}

#[test]
fn invalid_times_cannot_replace_saved_hours_and_can_still_be_disabled() {
    let mut window = Window::new(":memory:");
    let saved = Some((540, 1020));
    window.app.repo.set_quiet_hours(saved).unwrap();
    window.click("安静时段");
    window.rect("每天 09:00 起暂停，17:00 起恢复。");
    window.replace("09:00", "24:00");
    window.click("隐藏任务标题");
    window.click("保存");
    window.rect("开始时间无效，请填写 00:00 至 23:59");
    assert!(!window.app.repo.hide_notification_titles().unwrap());
    window.replace("24:00", "17:00");
    window.click("保存");
    window.rect("开始和结束时间不能相同");
    assert_eq!(window.app.repo.quiet_hours().unwrap(), saved);
    window.click("取消");
    window.click("安静时段");
    window.rect("09:00");
    window.replace("17:00", "08:60");
    window.click("保存");
    window.rect("结束时间无效，请填写 00:00 至 23:59");
    assert_eq!(window.app.repo.quiet_hours().unwrap(), saved);
    window.click("启用安静时段");
    window.click("保存");
    assert_eq!(window.app.repo.quiet_hours().unwrap(), None);
    assert!(!window.app.repo.hide_notification_titles().unwrap());
}

#[test]
fn cancel_discards_edits_without_writing_back_even_the_original_value() {
    let mut window = Window::new(":memory:");
    window.click("安静时段");
    window.click("启用安静时段");
    window.replace("22:00", "21:15");
    window.click("隐藏任务标题");
    assert_eq!(window.app.repo.quiet_hours().unwrap(), None);
    assert!(!window.app.repo.hide_notification_titles().unwrap());
    // A change outside the open dialog must survive cancellation.
    let updated = Some((720, 810));
    window.app.repo.set_quiet_hours(updated).unwrap();
    window.rect("每天 21:15 起暂停，次日 08:00 起恢复。");
    window.click("取消");
    assert!(window.locate("启用安静时段").is_none());
    assert_eq!(window.app.repo.quiet_hours().unwrap(), updated);
    assert!(!window.app.repo.hide_notification_titles().unwrap());
    window.click("安静时段");
    window.rect("每天 12:00 起暂停，13:30 起恢复。");
    window.click("保存");
    assert!(!window.app.repo.hide_notification_titles().unwrap());
}

#[test]
fn unavailable_settings_allow_retry_without_losing_the_draft() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("retry.db");
    let mut window = Window::new(&path);
    let db = study_task_store::open_development_database(&path).unwrap();
    let offline = "ALTER TABLE settings RENAME TO unavailable_settings";
    let online = "ALTER TABLE unavailable_settings RENAME TO settings";
    db.execute_batch(offline).unwrap();
    window.click("安静时段");
    window.assert_store_error("无法读取安静时段，请重试。");
    assert!(window.locate("保存").is_none());
    db.execute_batch(online).unwrap();
    window.click("重试");
    window.click("启用安静时段");
    window.replace("08:00", "07:30");
    window.click("隐藏任务标题");
    db.execute_batch(offline).unwrap();
    window.click("保存");
    window.assert_store_error("保存失败，已保留本次修改，请重试。");
    window.rect("07:30");
    db.execute_batch(online).unwrap();
    assert_eq!(window.app.repo.quiet_hours().unwrap(), None);
    assert!(!window.app.repo.hide_notification_titles().unwrap());
    window.click("保存");
    assert_eq!(window.app.repo.quiet_hours().unwrap(), Some((1320, 450)));
    assert!(window.app.repo.hide_notification_titles().unwrap());
}

#[test]
fn privacy_read_error_blocks_saving_until_both_preferences_reload() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("privacy-read.db");
    let mut window = Window::new(&path);
    window
        .app
        .repo
        .set_notification_preferences(None, true)
        .unwrap();
    let db = study_task_store::open_development_database(&path).unwrap();
    // SQLite overflows on abs(i64::MIN) only for a matching row. Quiet hours are absent.
    db.execute_batch(
        "ALTER TABLE settings RENAME TO saved_settings;
         CREATE VIEW settings AS
         SELECT key, abs(-9223372036854775808) AS value FROM saved_settings;",
    )
    .unwrap();
    assert_eq!(window.app.repo.quiet_hours().unwrap(), None);
    assert!(window.app.repo.hide_notification_titles().is_err());
    window.click("安静时段");
    window.assert_store_error("无法读取通知隐私设置，请重试。");
    assert!(window.locate("保存").is_none());
    assert!(window.locate("隐藏任务标题").is_none());

    // Seed through the connection that restored the table. Retry refreshes the reader's schema.
    db.execute_batch(
        "DROP VIEW settings;
         ALTER TABLE saved_settings RENAME TO settings;
         INSERT INTO settings(key, value) VALUES('preview:quiet-hours', '[540,1020]');",
    )
    .unwrap();
    window.click("重试");
    window.rect("每天 09:00 起暂停，17:00 起恢复。");
    window.click("保存");
    assert!(window.locate("取消").is_none());
    assert!(window.app.repo.hide_notification_titles().unwrap());
    assert_eq!(window.app.repo.quiet_hours().unwrap(), Some((540, 1020)));
}
