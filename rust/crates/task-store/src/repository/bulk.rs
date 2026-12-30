use super::*;
use std::{collections::HashSet, fmt};
use study_task_domain::overrides;

#[derive(Clone, Copy)]
pub enum BulkAction {
    Complete,
    Pending,
    /// P1 through P4, or None for automatic priority.
    Priority(Option<u8>),
}

/// In-memory undo for the rows actually changed by a single committed batch.
pub struct BulkUndo(Vec<UndoItem>);

impl BulkUndo {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for BulkUndo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BulkUndo")
            .field("len", &self.len())
            .finish()
    }
}

struct UndoItem {
    id: String,
    revision: i32,
    overrides: u32,
    previous: Previous,
}

enum Previous {
    State { state: State, acknowledged: String },
    Priority(Option<u8>),
}

impl BulkAction {
    fn apply_to(self, old: &Task) -> Result<Option<(Task, Previous)>> {
        let next = match self {
            Self::Complete => State::Completed,
            Self::Pending => State::Pending,
            Self::Priority(priority) => {
                if old.priority_override == priority {
                    return Ok(None);
                }
                // A full edit also trims imported text. Take only the domain's priority edit.
                let mut edited = old.clone();
                edited.edit(Draft {
                    priority_override: priority,
                    ..Draft::from(old)
                })?;
                let mut task = old.clone();
                task.priority_override = edited.priority_override;
                task.overrides |= edited.overrides & overrides::PRIORITY;
                return Ok(Some((task, Previous::Priority(old.priority_override))));
            }
        };
        // Reapplying a state would pin a platform value and acknowledge outstanding changes.
        if old.state == next {
            return Ok(None);
        }
        let mut task = old.clone();
        task.set_state(next)?;
        let previous = Previous::State {
            state: old.state,
            acknowledged: old.platform_attention_acknowledged_token.clone(),
        };
        Ok(Some((task, previous)))
    }
}

impl UndoItem {
    fn restore(&self, task: &mut Task) {
        let mask = match &self.previous {
            Previous::State {
                state,
                acknowledged,
            } => {
                task.state = *state;
                task.platform_attention_acknowledged_token
                    .clone_from(acknowledged);
                overrides::STATE
            }
            Previous::Priority(priority) => {
                task.priority_override = *priority;
                overrides::PRIORITY
            }
        };
        task.overrides = (task.overrides & !mask) | (self.overrides & mask);
    }
}

fn bulk_task(db: &Connection, id: &str, revision: i32) -> Result<Task> {
    let task = load_task(db, id, revision)?;
    if task.missing_from_platform() {
        return Err(StoreError::Conflict);
    }
    Ok(task)
}

fn save_bulk_task(
    db: &Connection,
    courses: &mut HashMap<String, Courses>,
    task: &mut Task,
    now: DateTime<Utc>,
) -> Result<()> {
    update_task(db, task, now)?;
    let settings = Courses::cached(db, courses, &task.platform_id)?;
    reconcile(db, task, now, settings.recorded(task))
}

impl Repository {
    /// Validate every selected revision, even for rows already at the target value.
    /// Only changed rows advance their revisions and participate in undo.
    pub fn apply_bulk(
        &mut self,
        items: &[(String, i32)],
        action: BulkAction,
        now: DateTime<Utc>,
    ) -> Result<BulkUndo> {
        if matches!(action, BulkAction::Priority(Some(p)) if !(1..=4).contains(&p)) {
            return Err(RuleError::InvalidDraft.into());
        }
        let mut seen = HashSet::with_capacity(items.len());
        if items.iter().any(|(id, _)| !seen.insert(id)) {
            return Err(StoreError::InvalidData);
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut courses = HashMap::new();
        let mut undo = Vec::new();
        for (id, revision) in items {
            let old = bulk_task(&tx, id, *revision)?;
            if let Some((mut task, previous)) = action.apply_to(&old)? {
                save_bulk_task(&tx, &mut courses, &mut task, now)?;
                timeline::record(&tx, Some(&old), &task, EventOrigin::Batch)?;
                undo.push(UndoItem {
                    id: task.id,
                    revision: task.revision,
                    overrides: old.overrides,
                    previous,
                });
            }
        }
        tx.commit()?;
        Ok(BulkUndo(undo))
    }

    /// Require every post-batch revision to still match, including after a reopen.
    pub fn undo_bulk(&mut self, undo: &BulkUndo, now: DateTime<Utc>) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut courses = HashMap::new();
        for item in &undo.0 {
            let old = bulk_task(&tx, &item.id, item.revision)?;
            let mut task = old.clone();
            item.restore(&mut task);
            save_bulk_task(&tx, &mut courses, &mut task, now)?;
            timeline::record(&tx, Some(&old), &task, EventOrigin::Undo)?;
        }
        tx.commit()?;
        Ok(())
    }
}
