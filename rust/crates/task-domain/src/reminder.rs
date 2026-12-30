use crate::{Task, hash};
use chrono::{DateTime, TimeDelta, Utc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Kind {
    NewTask,
    DueSoon,
    Overdue,
    PlatformChanged,
}

pub struct Plan {
    pub id: String,
    pub kind: Kind,
    pub due_ms: i64,
    pub deadline_ms: Option<i64>,
}
impl Plan {
    pub fn new_task(t: &Task, now: DateTime<Utc>) -> Self {
        Self {
            id: hash(&format!("{}|NewTask|new", t.id)),
            kind: Kind::NewTask,
            due_ms: now.timestamp_millis(),
            deadline_ms: None,
        }
    }
}
impl Task {
    pub fn plans(&self, now: DateTime<Utc>) -> Vec<Plan> {
        let mut plans = Vec::new();
        if !self.active() {
            return plans;
        }
        if let Some(d) = self.trusted_deadline() {
            let ms = d.timestamp_millis();
            for (kind, offset, label) in [
                (Kind::DueSoon, -24, "DueSoon"),
                (Kind::Overdue, 2, "Overdue"),
            ] {
                if kind == Kind::DueSoon && now > d {
                    continue;
                }
                plans.push(Plan {
                    id: hash(&format!("{}|{}|{}", self.id, label, ms)),
                    kind,
                    due_ms: ms + TimeDelta::hours(offset).num_milliseconds(),
                    deadline_ms: Some(ms),
                });
            }
        }
        if self.attention() {
            plans.push(Plan {
                id: hash(&format!(
                    "{}|PlatformChanged|{}",
                    self.id, self.platform_attention_token
                )),
                kind: Kind::PlatformChanged,
                due_ms: now.timestamp_millis(),
                deadline_ms: None,
            });
        }
        plans
    }
}
