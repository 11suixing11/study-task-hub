use super::{decode_task, open_development_database};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path};
use study_task_domain::{Draft, Kind, RuleError, Source, State, Task};

mod bulk;
mod delivery;
mod inbox;
mod portal;
mod presets;
mod study;
mod sync;
mod timeline;
pub use bulk::{BulkAction, BulkUndo};
pub use delivery::*;
pub use inbox::*;
pub use portal::*;
pub use presets::SavedFilter;
pub use study::StudyProgress;
pub use sync::*;
pub use timeline::{EventOrigin, TaskEvent};
pub struct Repository(Connection);
#[derive(Default)]
pub enum LinkEdit {
    #[default]
    Keep,
    Replace(Vec<u8>),
    Remove,
}
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("无法访问开发任务库")]
    Database(#[from] rusqlite::Error),
    #[error("任务或设置格式异常，操作已取消")]
    InvalidData,
    #[error("任务已被更新或删除，请刷新清单")]
    Conflict,
    #[error("同一字段已被更新，请刷新后重新编辑")]
    EditConflict,
    #[error("请填写对应平台官网的 HTTPS 任务地址")]
    UnsafeAddress,
    #[error("无法使用本机保护的链接，原数据已保留")]
    Protection,
    #[error(transparent)]
    Rule(#[from] RuleError),
}
type Result<T> = std::result::Result<T, StoreError>;

pub enum Change {
    Edit(Draft),
    SetState(State),
    Acknowledge,
    Observation {
        state: Option<State>,
        evidence: String,
    },
}

impl Repository {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self(open_development_database(path)?))
    }

    pub fn list(&self) -> Result<Vec<Task>> {
        let tx = self.0.unchecked_transaction()?;
        let mut stmt =
            tx.prepare("SELECT id,revision,source_key,payload FROM tasks ORDER BY id")?;
        let mut rows = stmt.query([])?;
        let mut result = Vec::new();
        let mut courses = HashMap::new();
        while let Some(row) = rows.next()? {
            let task = decode_task(row)?.ok_or(StoreError::InvalidData)?;
            let settings = Courses::cached(&tx, &mut courses, &task.platform_id)?;
            if settings.visible(&task) {
                result.push(task);
            }
        }
        Ok(result)
    }

    /// Read the latest task and its course settings from the same snapshot.
    /// Missing and hidden tasks both return None, as in the visible list.
    pub fn visible_task(&self, id: &str) -> Result<Option<Task>> {
        let tx = self.0.unchecked_transaction()?;
        let Some(decoded) = tx
            .query_row(
                "SELECT id,revision,source_key,payload FROM tasks WHERE id=?1",
                [id],
                decode_task,
            )
            .optional()?
        else {
            return Ok(None);
        };
        let task = decoded.ok_or(StoreError::InvalidData)?;
        let settings = Courses::load(&tx, &task.platform_id)?;
        Ok(settings.visible(&task).then_some(task))
    }

    pub fn create(&mut self, draft: Draft, now: DateTime<Utc>) -> Result<Task> {
        self.create_with_link(draft, None, now)
    }
    pub fn link(&self, t: &Task) -> Result<Option<Vec<u8>>> {
        self.0
            .query_row(
                "SELECT protected_link FROM tasks WHERE id=? AND revision=?",
                params![t.id, t.revision],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(StoreError::Conflict)
    }
    pub fn create_with_link(
        &mut self,
        draft: Draft,
        link: Option<Vec<u8>>,
        now: DateTime<Utc>,
    ) -> Result<Task> {
        let task = Task::manual(draft, now)?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut courses = Courses::load(&tx, &task.platform_id)?;
        courses.include_manual(&tx, &task)?;
        tx.execute(
            "INSERT INTO tasks(id,revision,payload,protected_link) VALUES(?1,?2,?3,?4)",
            params![task.id, task.revision, encode(&task)?, link],
        )?;
        timeline::record(&tx, None, &task, EventOrigin::Manual)?;
        reconcile(&tx, &task, now, true)?;
        tx.commit()?;
        Ok(task)
    }

    pub fn change(
        &mut self,
        id: &str,
        revision: i32,
        change: Change,
        now: DateTime<Utc>,
    ) -> Result<Task> {
        self.change_with_link(id, revision, change, LinkEdit::Keep, now)
    }
    pub fn change_with_link(
        &mut self,
        id: &str,
        revision: i32,
        change: Change,
        link: LinkEdit,
        now: DateTime<Utc>,
    ) -> Result<Task> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old = load_task(&tx, id, revision)?;
        let mut task = old.clone();
        let origin = if matches!(change, Change::Observation { .. }) {
            EventOrigin::Sync
        } else {
            EventOrigin::Manual
        };
        match change {
            Change::Edit(draft) => task.edit(draft)?,
            Change::SetState(state) => task.set_state(state)?,
            Change::Acknowledge => task.acknowledge(),
            Change::Observation { state, evidence } => task.observe(state, &evidence, now),
        }
        if !matches!(link, LinkEdit::Keep) {
            if task.source != Source::Manual {
                task.overrides |= study_task_domain::overrides::LINK;
            }
            let bytes = if let LinkEdit::Replace(v) = link {
                Some(v)
            } else {
                None
            };
            tx.execute(
                "UPDATE tasks SET protected_link=? WHERE id=?",
                params![bytes, id],
            )?;
        }
        update_task(&tx, &mut task, now)?;
        timeline::record(&tx, Some(&old), &task, origin)?;
        let mut courses = Courses::load(&tx, &task.platform_id)?;
        if task.source == Source::Manual {
            courses.include_manual(&tx, &task)?;
        }
        reconcile(&tx, &task, now, courses.recorded(&task))?;
        tx.commit()?;
        Ok(task)
    }

    pub fn delete(&mut self, id: &str, revision: i32) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let task = load_task(&tx, id, revision)?;
        if task.source != Source::Manual {
            return Err(StoreError::Conflict);
        }
        let deleted = tx.execute(
            "DELETE FROM tasks WHERE id=?1 AND revision=?2",
            params![id, revision],
        )?;
        if deleted != 1 {
            return Err(StoreError::Conflict);
        }
        tx.commit()?;
        Ok(())
    }
}

fn load_task(db: &Connection, id: &str, revision: i32) -> Result<Task> {
    db.query_row(
        "SELECT id,revision,source_key,payload FROM tasks WHERE id=?1 AND revision=?2",
        params![id, revision],
        decode_task,
    )
    .optional()?
    .ok_or(StoreError::Conflict)?
    .ok_or(StoreError::InvalidData)
}

fn update_task(db: &Connection, task: &mut Task, now: DateTime<Utc>) -> Result<()> {
    let revision = task.revision;
    task.revision = revision.checked_add(1).ok_or(StoreError::InvalidData)?;
    task.updated_at_utc = now;
    let changed = db.execute(
        "UPDATE tasks SET revision=?1,payload=?2 WHERE id=?3 AND revision=?4",
        params![task.revision, encode(task)?, task.id, revision],
    )?;
    if changed != 1 {
        return Err(StoreError::Conflict);
    }
    Ok(())
}

fn encode(task: &Task) -> Result<String> {
    serde_json::to_string(task).map_err(|_| StoreError::InvalidData)
}

struct Courses {
    value: Value,
    confirmed: bool,
    all: bool,
    hide: bool,
}
impl Courses {
    fn cached<'a>(
        db: &Connection,
        cache: &'a mut HashMap<String, Self>,
        platform: &str,
    ) -> Result<&'a Self> {
        use std::collections::hash_map::Entry;
        Ok(match cache.entry(platform.to_owned()) {
            Entry::Vacant(entry) => entry.insert(Self::load(db, platform)?),
            Entry::Occupied(entry) => entry.into_mut(),
        })
    }

    fn load(db: &Connection, platform: &str) -> Result<Self> {
        let raw: Option<String> = db
            .query_row(
                "SELECT value FROM settings WHERE key=?1",
                [format!("course-recording:{platform}")],
                |r| r.get(0),
            )
            .optional()?;
        let value: Value = serde_json::from_str(raw.as_deref().unwrap_or("{}"))
            .map_err(|_| StoreError::InvalidData)?;
        if !value.is_object() {
            return Err(StoreError::InvalidData);
        }
        let flag = |key: &str, default: bool| match value.get(key) {
            None => Ok(default),
            Some(v) => v.as_bool().ok_or(StoreError::InvalidData),
        };
        let confirmed = flag("SelectionConfirmed", false)?;
        let all = flag("RecordAllCourses", false)?;
        let hide = flag("HideUnselectedTasks", true)?;
        if let Some(keys) = value.get("SelectedCourseKeys") {
            if !keys
                .as_array()
                .is_some_and(|a| a.iter().all(Value::is_string))
            {
                return Err(StoreError::InvalidData);
            }
        }
        Ok(Self {
            value,
            confirmed,
            all,
            hide,
        })
    }
    fn selected(&self, t: &Task) -> bool {
        let key = t.course_key();
        self.confirmed
            && (self.all
                || self.value["SelectedCourseKeys"]
                    .as_array()
                    .is_some_and(|keys| keys.iter().any(|k| k == &key)))
    }
    fn visible(&self, t: &Task) -> bool {
        !self.confirmed || !self.hide || self.selected(t)
    }
    fn recorded(&self, t: &Task) -> bool {
        t.source == Source::Manual && !self.confirmed || self.selected(t)
    }
    fn include_manual(&mut self, tx: &Connection, t: &Task) -> Result<()> {
        if !self.confirmed || self.selected(t) {
            return Ok(());
        }
        let rev = self
            .value
            .get("Revision")
            .map_or(Some(0), Value::as_i64)
            .filter(|r| *r >= 0)
            .and_then(|r| r.checked_add(1))
            .ok_or(StoreError::InvalidData)?;
        self.value["Revision"] = json!(rev);
        if self.value.get("SelectedCourseKeys").is_none() {
            self.value["SelectedCourseKeys"] = json!([]);
        }
        self.value["SelectedCourseKeys"]
            .as_array_mut()
            .ok_or(StoreError::InvalidData)?
            .push(json!(t.course_key()));
        tx.execute(
            "UPDATE settings SET value=?1 WHERE key=?2",
            params![
                self.value.to_string(),
                format!("course-recording:{}", t.platform_id)
            ],
        )?;
        Ok(())
    }
}

fn reconcile(db: &Connection, t: &Task, now: DateTime<Utc>, recorded: bool) -> Result<()> {
    let plans = if recorded { t.plans(now) } else { Vec::new() };
    let mut stmt =
        db.prepare("SELECT id,kind FROM reminders WHERE task_id=?1 AND state!='requested'")?;
    let existing = stmt
        .query_map([&t.id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, kind) in existing {
        if !recorded
            || !t.active()
            || (kind != Kind::NewTask as i32 && !plans.iter().any(|p| p.id == id))
        {
            db.execute("DELETE FROM reminders WHERE id=?1", [id])?;
        }
    }
    for p in plans {
        db.execute("INSERT INTO reminders(id,task_id,kind,due_utc,deadline_utc) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO NOTHING",params![p.id,t.id,p.kind as u8,p.due_ms,p.deadline_ms])?;
    }
    Ok(())
}
