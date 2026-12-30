use super::{Repository, Result, StoreError};
use chrono::Datelike;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use study_task_domain::{Filter, PLATFORMS, TimeFilter};

const KEY: &str = "preview:saved-filters";
const MAX_FILTERS: usize = 12;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedFilter {
    pub name: String,
    pub filter: Filter,
}

impl SavedFilter {
    fn valid(&self) -> bool {
        let filter = &self.filter;
        if self.name.trim() != self.name
            || !(1..=24).contains(&self.name.chars().count())
            || self.name.chars().any(char::is_control)
            || filter.search.chars().count() > 200
        {
            return false;
        }
        let known = |id: &str| PLATFORMS.iter().any(|&(platform, _)| platform == id);
        if !filter.platform.is_empty() && !known(&filter.platform) {
            return false;
        }
        // Task::course_key is stable even while the course is hidden or unavailable.
        if !filter.course_key.is_empty() {
            let Some((id, hash)) = filter.course_key.split_once(':') else {
                return false;
            };
            if !known(id)
                || (!filter.platform.is_empty() && filter.platform != id)
                || hash.len() != 64
                || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return false;
            }
        }
        if let TimeFilter::Custom(start, end) = filter.time {
            return (start.is_some() || end.is_some())
                && start.zip(end).is_none_or(|(a, b)| a <= b)
                && [start, end]
                    .into_iter()
                    .flatten()
                    .all(|date| (1..=9999).contains(&date.year()));
        }
        true
    }
}

fn load(db: &Connection) -> Result<Vec<SavedFilter>> {
    let mut statement = db.prepare("SELECT value FROM settings WHERE key=?1")?;
    let mut rows = statement.query([KEY])?;
    let Some(row) = rows.next()? else {
        return Ok(Vec::new());
    };
    let raw = row
        .get_ref(0)?
        .as_str()
        .map_err(|_| StoreError::InvalidData)?;
    // Even 12 fully escaped entries fit. Bound parsing of a corrupt setting.
    if raw.len() > 64 * 1024 {
        return Err(StoreError::InvalidData);
    }
    // A serde error may contain the original text. Keep it out of diagnostics.
    let entries: Vec<SavedFilter> =
        serde_json::from_str(raw).map_err(|_| StoreError::InvalidData)?;
    let mut names = HashSet::new();
    if entries.len() > MAX_FILTERS || entries.iter().any(|s| !s.valid() || !names.insert(&s.name)) {
        return Err(StoreError::InvalidData);
    }
    Ok(entries)
}

impl Repository {
    pub fn saved_filters(&self) -> Result<Vec<SavedFilter>> {
        load(&self.0)
    }

    pub fn save_filter(&mut self, name: &str, filter: &Filter) -> Result<()> {
        let saved = SavedFilter {
            name: name.trim().to_owned(),
            filter: filter.clone(),
        };
        if !saved.valid() {
            return Err(StoreError::InvalidData);
        }
        self.update_saved_filters(|entries| {
            if entries.iter().any(|s| s.name == saved.name) {
                return Err(StoreError::Conflict);
            }
            if entries.len() >= MAX_FILTERS {
                return Err(StoreError::InvalidData);
            }
            entries.push(saved);
            Ok(())
        })
    }

    pub fn delete_filter(&mut self, saved: &SavedFilter) -> Result<()> {
        self.update_saved_filters(|entries| {
            let index = entries
                .iter()
                .position(|entry| entry == saved)
                .ok_or(StoreError::Conflict)?;
            entries.remove(index);
            Ok(())
        })
    }

    fn update_saved_filters(
        &mut self,
        change: impl FnOnce(&mut Vec<SavedFilter>) -> Result<()>,
    ) -> Result<()> {
        // Read only after acquiring the write lock so other windows' changes survive.
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut entries = load(&tx)?;
        change(&mut entries)?;
        let raw = serde_json::to_string(&entries).map_err(|_| StoreError::InvalidData)?;
        let changed = tx.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![KEY, raw],
        )?;
        if changed != 1 {
            return Err(StoreError::Conflict);
        }
        tx.commit()?;
        Ok(())
    }
}
