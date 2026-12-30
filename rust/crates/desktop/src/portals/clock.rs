use std::time::{Duration, Instant};

use study_task_store::PORTALS;

const INITIAL_DELAY: Duration = Duration::from_secs(30);
const INTERVAL: Duration = Duration::from_secs(30 * 60);

pub(super) struct Schedule {
    // 按 PORTALS 的固定顺序保存到期时间，启用列表只参与本次筛选。
    next: [Instant; PORTALS.len()],
    cursor: usize,
}

impl Schedule {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            next: [now + INITIAL_DELAY; PORTALS.len()],
            cursor: 0,
        }
    }

    pub(super) fn due(&mut self, now: Instant, enabled: &[&str]) -> Option<&'static str> {
        for offset in 0..PORTALS.len() {
            let index = (self.cursor + offset) % PORTALS.len();
            let id = PORTALS[index];
            if self.next[index] <= now && enabled.contains(&id) {
                self.next[index] = now + INTERVAL;
                self.cursor = (index + 1) % PORTALS.len();
                return Some(id);
            }
        }
        None
    }

    pub(super) fn postpone(&mut self, id: &str, now: Instant) {
        if let Some(index) = PORTALS.iter().position(|&portal| portal == id) {
            self.next[index] = now + INTERVAL;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatches_one_site_per_call_after_startup() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        let at = |secs| start + Duration::from_secs(secs);

        assert_eq!(schedule.due(at(29), PORTALS), None);
        for &id in PORTALS {
            assert_eq!(schedule.due(at(30), PORTALS), Some(id));
        }
        assert_eq!(schedule.due(at(30), PORTALS), None);
        assert_eq!(schedule.due(at(1829), PORTALS), None);
        assert_eq!(schedule.due(at(1830), PORTALS), Some(PORTALS[0]));
    }

    #[test]
    fn rotates_even_when_every_site_is_due_at_every_poll() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        let mut now = start + Duration::from_secs(30);

        for &id in PORTALS.iter().chain(PORTALS) {
            assert_eq!(schedule.due(now, PORTALS), Some(id));
            now += Duration::from_secs(1800);
        }
    }

    #[test]
    fn configuration_changes_preserve_individual_deadlines() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        let at = |secs| start + Duration::from_secs(secs);
        let enabled = &["unknown", "mooc", "mooc"];

        assert_eq!(schedule.due(at(30), &[]), None);
        assert_eq!(schedule.due(at(30), &["unknown"]), None);
        assert_eq!(schedule.due(at(60), enabled), Some("mooc"));
        assert_eq!(schedule.due(at(60), enabled), None);
        assert_eq!(schedule.due(at(90), &["xuetang"]), Some("xuetang"));
        assert_eq!(schedule.due(at(1859), enabled), None);
        assert_eq!(schedule.due(at(1860), enabled), Some("mooc"));
    }

    #[test]
    fn manual_sync_only_postpones_the_selected_site() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        let at = |secs| start + Duration::from_secs(secs);
        let enabled = &["yuketang", "changjiang"];

        schedule.postpone("yuketang", at(10));
        schedule.postpone("unknown", at(20));
        assert_eq!(schedule.due(at(30), enabled), Some("changjiang"));
        schedule.postpone("changjiang", at(60));
        assert_eq!(schedule.due(at(1809), enabled), None);
        assert_eq!(schedule.due(at(1810), enabled), Some("yuketang"));
        assert_eq!(schedule.due(at(1859), enabled), None);
        assert_eq!(schedule.due(at(1860), enabled), Some("changjiang"));
    }
}
