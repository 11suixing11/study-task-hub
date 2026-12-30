use super::{Repository, Result, StoreError};
use chrono::{DateTime, Local, Utc};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use study_task_domain::{DeadlineKind, Evidence, Source, State, Task, overrides};

const LIMIT: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventOrigin {
    Manual,
    Sync,
    Batch,
    Undo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskEvent {
    pub revision: i32,
    pub at: DateTime<Utc>,
    pub origin: EventOrigin,
    pub summary: String,
}

// No free text in the stored format. Render even old rows from the same closed
// vocabulary, converting UTC instants to the reader's local zone at read time.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    at: DateTime<Utc>,
    origin: EventOrigin,
    changes: Vec<Detail>,
}

#[derive(Serialize, Deserialize)]
enum Detail {
    Created(State, Deadline),
    Status(State, State),
    Observed(Option<State>, Option<State>),
    Due(Deadline, Deadline),
    Title,
    Platform,
    Course,
    Start,
    Notes,
    Progress,
    Score,
    Priority,
    Review(bool),
    Attention(bool),
    Acknowledged,
    History(bool),
}

#[derive(PartialEq, Serialize, Deserialize)]
enum Deadline {
    Unknown,
    None,
    Invalid(DateTime<Utc>),
    Manual(DateTime<Utc>),
    Platform(DateTime<Utc>, Evidence),
}

// Same date range as Draft::validate, with room for the local UTC offset.
fn valid_time(at: DateTime<Utc>) -> bool {
    (-62_135_510_400_000..253_402_214_400_000).contains(&at.timestamp_millis())
        && at.timestamp_subsec_nanos() < 1_000_000_000
}

impl Deadline {
    fn from_task(task: &Task) -> Self {
        let Some(at) = task.deadline_utc else {
            return if task.deadline_kind == DeadlineKind::None {
                Self::None
            } else {
                Self::Unknown
            };
        };
        if task.deadline_kind != DeadlineKind::Known
            || task.begin_utc.is_some_and(|start| start > at)
            || !valid_time(at)
        {
            Self::Invalid(at)
        } else if task.source == Source::Manual || task.overrides & overrides::DEADLINE != 0 {
            Self::Manual(at)
        } else {
            Self::Platform(at, task.deadline_evidence)
        }
    }

    fn label(&self) -> String {
        let (at, basis) = match self {
            Self::Unknown => return "时间未知（待核对）".into(),
            Self::None => return "无截止时间".into(),
            Self::Invalid(at) => (at, "时间无效，待核对"),
            Self::Manual(at) => (at, "手动确认，可信"),
            Self::Platform(at, Evidence::PlatformDate) => (at, "平台明确，可信"),
            Self::Platform(at, Evidence::InferredYear) => (at, "年份推定"),
            Self::Platform(at, Evidence::RemainingTime) => (at, "剩余时间估算"),
            Self::Platform(at, Evidence::Unknown) => (at, "原记录待核对"),
        };
        if !valid_time(*at) {
            return "时间无效（待核对）".into();
        }
        let local = at.with_timezone(&Local);
        format!("{}（{basis}）", local.format("%Y-%m-%d %H:%M:%S%.f UTC%:z"))
    }
}

fn status(state: State) -> &'static str {
    match state {
        State::Pending => "待办",
        State::Completed => "已完成",
        State::Ignored => "已忽略",
        State::Returned => "被打回",
        State::NeedsReview => "待核对",
    }
}

impl Detail {
    fn label(&self) -> String {
        match self {
            Self::Created(state, due) => {
                format!("新增任务，状态 {}，截止 {}", status(*state), due.label())
            }
            Self::Status(a, b) => format!("状态 {} → {}", status(*a), status(*b)),
            Self::Observed(a, b) => format!(
                "官网状态 {} → {}",
                a.map_or("未知", status),
                b.map_or("未知", status)
            ),
            Self::Due(a, b) => format!("截止 {} → {}", a.label(), b.label()),
            Self::Title => "标题已修改".into(),
            Self::Platform => "平台已修改".into(),
            Self::Course => "课程已修改".into(),
            Self::Start => "开放时间已修改".into(),
            Self::Notes => "备注已修改".into(),
            Self::Progress => "进度已修改".into(),
            Self::Score => "成绩已修改".into(),
            Self::Priority => "优先级已修改".into(),
            Self::Review(true) => "标为待核对".into(),
            Self::Review(false) => "解除待核对".into(),
            Self::Attention(true) => "官网要求有变化".into(),
            Self::Attention(false) => "官网变化提示已解除".into(),
            Self::Acknowledged => "已确认官网变化".into(),
            Self::History(true) => "移入历史任务".into(),
            Self::History(false) => "从历史任务恢复".into(),
        }
    }
}

fn changed_fields(old: &Task, task: &Task) -> Vec<Detail> {
    let mut result = Vec::new();
    if old.state != task.state {
        result.push(Detail::Status(old.state, task.state));
    } else if old.platform_observed_state != task.platform_observed_state {
        // A manual override can leave the saved state unchanged.
        result.push(Detail::Observed(
            old.platform_observed_state,
            task.platform_observed_state,
        ));
    }
    let prior_due = Deadline::from_task(old);
    let due = Deadline::from_task(task);
    if prior_due != due {
        result.push(Detail::Due(prior_due, due));
    }
    for (changed, detail) in [
        (old.title != task.title, Detail::Title),
        (old.platform_id != task.platform_id, Detail::Platform),
        (old.course_name != task.course_name, Detail::Course),
        (old.begin_utc != task.begin_utc, Detail::Start),
        (old.notes != task.notes, Detail::Notes),
        (
            old.progress_percent != task.progress_percent,
            Detail::Progress,
        ),
        (old.score_text != task.score_text, Detail::Score),
        (
            old.priority_override != task.priority_override,
            Detail::Priority,
        ),
    ] {
        if changed {
            result.push(detail);
        }
    }
    result
}

fn changes(previous: Option<&Task>, task: &Task) -> Vec<Detail> {
    let mut result = match previous {
        Some(old) => changed_fields(old, task),
        None => vec![Detail::Created(task.state, Deadline::from_task(task))],
    };
    let missing = task.missing_from_platform();
    if previous.is_some_and(Task::missing_from_platform) != missing {
        result.push(Detail::History(missing));
    }
    // History masks both flags. Archiving a task does not acknowledge anything.
    if missing {
        return result;
    }
    let review = task.needs_verification();
    if previous.is_some_and(Task::needs_verification) != review {
        result.push(Detail::Review(review));
    }
    let attention = task.attention();
    if previous.is_some_and(Task::attention) != attention {
        let acknowledged = !task.platform_attention_token.is_empty()
            && task.platform_attention_token == task.platform_attention_acknowledged_token;
        result.push(if acknowledged {
            Detail::Acknowledged
        } else {
            Detail::Attention(attention)
        });
    }
    result
}

pub(super) fn record(
    db: &Connection,
    previous: Option<&Task>,
    task: &Task,
    origin: EventOrigin,
) -> Result<()> {
    let changes = changes(previous, task);
    if changes.is_empty() {
        return Ok(());
    }
    if !valid_time(task.updated_at_utc) {
        return Err(StoreError::InvalidData);
    }
    let event = Event {
        at: task.updated_at_utc,
        origin,
        changes,
    };
    let json = serde_json::to_string(&event).map_err(|_| StoreError::InvalidData)?;
    let inserted = db.execute(
        "INSERT INTO task_events(task_id,revision,event) VALUES(?1,?2,?3)",
        params![task.id, task.revision, json],
    )?;
    if inserted != 1 {
        return Err(StoreError::InvalidData);
    }
    // Revisions may have gaps after unchanged syncs, and timestamps can tie.
    db.execute(
        "DELETE FROM task_events WHERE task_id=?1 AND revision <= (
             SELECT revision FROM task_events WHERE task_id=?1
             ORDER BY revision DESC LIMIT 1 OFFSET ?2
         )",
        params![task.id, LIMIT],
    )?;
    Ok(())
}

impl Repository {
    pub fn timeline(&self, id: &str) -> Result<Vec<TaskEvent>> {
        let mut stmt = self.0.prepare(
            "SELECT revision,event FROM task_events WHERE task_id=?1
             ORDER BY revision DESC LIMIT ?2",
        )?;
        let mut rows = stmt.query(params![id, LIMIT])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            let revision: i32 = row.get(0)?;
            let json = row
                .get_ref(1)?
                .as_str()
                .map_err(|_| StoreError::InvalidData)?;
            // All changes together fit well under 1 KiB. Bound parsing of corrupt rows.
            if revision <= 0 || json.len() > 1024 {
                return Err(StoreError::InvalidData);
            }
            let event: Event = serde_json::from_str(json).map_err(|_| StoreError::InvalidData)?;
            if !valid_time(event.at) || event.changes.is_empty() {
                return Err(StoreError::InvalidData);
            }
            let summary = event
                .changes
                .iter()
                .map(Detail::label)
                .collect::<Vec<_>>()
                .join("，");
            result.push(TaskEvent {
                revision,
                at: event.at,
                origin: event.origin,
                summary,
            });
        }
        Ok(result)
    }
}
