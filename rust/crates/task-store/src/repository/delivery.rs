use super::*;
use chrono::{Local, Timelike};
use study_task_domain::Plan;

const QUIET_HOURS_KEY: &str = "preview:quiet-hours";
const HIDE_TITLES_KEY: &str = "preview:hide-notification-titles";

pub struct Claim {
    id: String,
    until: i64,
    attempt: i32,
    /// Empty when the title was withheld at claim time.
    pub title: String,
    pub kind: Kind,
}
pub(super) fn enabled(db: &Connection) -> Result<bool> {
    let raw: Option<String> = db
        .query_row(
            "SELECT value FROM settings WHERE key='preview:notify'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(raw.as_deref() == Some("true"))
}

fn validate_quiet_hours((start, end): (u16, u16)) -> Result<()> {
    if start >= 1440 || end >= 1440 || start == end {
        return Err(StoreError::InvalidData);
    }
    Ok(())
}

fn read_quiet_hours(db: &Connection) -> Result<Option<(u16, u16)>> {
    let mut stmt = db.prepare("SELECT value FROM settings WHERE key=?1")?;
    let mut rows = stmt.query([QUIET_HOURS_KEY])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    // Only an absent key disables the policy. Corruption must not unmute delivery.
    let raw = row
        .get_ref(0)?
        .as_str()
        .map_err(|_| StoreError::InvalidData)?;
    let hours = serde_json::from_str(raw).map_err(|_| StoreError::InvalidData)?;
    validate_quiet_hours(hours)?;
    Ok(Some(hours))
}

fn read_hide_titles(db: &Connection) -> Result<bool> {
    // Legacy databases have no key. Once present, only explicit text "false" permits titles.
    let hidden = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value IS NOT 'false')",
        [HIDE_TITLES_KEY],
        |row| row.get(0),
    )?;
    Ok(hidden)
}

fn write_setting(db: &Connection, key: &str, value: &str) -> Result<()> {
    let changed = db.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [key, value],
    )?;
    if changed != 1 {
        return Err(StoreError::Conflict);
    }
    Ok(())
}

fn write_quiet_hours(db: &Connection, hours: Option<(u16, u16)>) -> Result<()> {
    if let Some(hours) = hours {
        validate_quiet_hours(hours)?;
        write_setting(db, QUIET_HOURS_KEY, &json!(hours).to_string())?;
    } else {
        let deleted = db.execute("DELETE FROM settings WHERE key=?1", [QUIET_HOURS_KEY])?;
        // Zero changes can mean the key was already absent or a trigger ignored the delete.
        if deleted == 0 && read_quiet_hours(db)?.is_some() {
            return Err(StoreError::Conflict);
        }
    }
    Ok(())
}

fn is_quiet(now: DateTime<Utc>, (start, end): (u16, u16)) -> bool {
    let minute = (now.with_timezone(&Local).num_seconds_from_midnight() / 60) as u16;
    if start < end {
        (start..end).contains(&minute)
    } else {
        minute >= start || minute < end
    }
}

impl Repository {
    pub fn notifications(&self) -> Result<bool> {
        enabled(&self.0)
    }
    pub fn set_notifications(&mut self, on: bool) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO settings VALUES('preview:notify',?)",
            [on.to_string()],
        )?;
        Ok(())
    }

    /// Local minutes since midnight, start inclusive and end exclusive.
    pub fn quiet_hours(&self) -> Result<Option<(u16, u16)>> {
        read_quiet_hours(&self.0)
    }

    /// A later start wraps across midnight. None leaves notifications unrestricted by time.
    pub fn set_quiet_hours(&mut self, hours: Option<(u16, u16)>) -> Result<()> {
        write_quiet_hours(&self.0, hours)
    }

    /// Missing settings preserve legacy behavior. Malformed values hide titles.
    pub fn hide_notification_titles(&self) -> Result<bool> {
        read_hide_titles(&self.0)
    }

    /// Save both preferences atomically, independently of the notification switch.
    pub fn set_notification_preferences(
        &mut self,
        hours: Option<(u16, u16)>,
        hide_titles: bool,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        write_quiet_hours(&tx, hours)?;
        write_setting(&tx, HIDE_TITLES_KEY, &hide_titles.to_string())?;
        tx.commit()?;
        Ok(())
    }

    pub fn delivery_states(&self) -> Result<HashMap<String, String>> {
        let mut stmt = self.0.prepare("SELECT id,state FROM reminders")?;
        Ok(stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn claim(&mut self, now: DateTime<Utc>) -> Result<Vec<Claim>> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Keep scheduling during quiet hours, then revalidate the queue on the next normal poll.
        if !enabled(&tx)? || read_quiet_hours(&tx)?.is_some_and(|hours| is_quiet(now, hours)) {
            return Ok(vec![]);
        }
        let hide_titles = read_hide_titles(&tx)?;
        let ms = now.timestamp_millis();
        let until = ms + 120_000;
        let mut out = vec![];
        let mut stmt=tx.prepare("SELECT r.id AS rid,r.kind,r.attempts,r.deadline_utc,r.due_utc,t.id,t.revision,t.source_key,t.payload FROM reminders r JOIN tasks t ON t.id=r.task_id WHERE r.state IN ('processing','scheduled') AND due_utc<=?1 AND coalesce(lease_until_utc,0)<=?1 AND coalesce(next_attempt_utc,0)<=?1 ORDER BY due_utc,r.id LIMIT 32")?;
        let candidates = stmt
            .query_map([ms], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i32>(1)?,
                    r.get::<_, i32>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, i64>(4)?,
                    decode_task(r)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        for (id, k, n, deadline, due, t) in candidates {
            let t = t.ok_or(StoreError::InvalidData)?;
            let current = t
                .plans(now)
                .into_iter()
                .chain([Plan::new_task(&t, now)])
                .find(|p| {
                    p.id == id
                        && p.kind as i32 == k
                        && p.deadline_ms == deadline
                        && (deadline.is_none() || p.due_ms == due)
                });
            let recorded = Courses::load(&tx, &t.platform_id)?.recorded(&t);
            let Some(plan) = current.filter(|_| t.active() && recorded) else {
                tx.execute("DELETE FROM reminders WHERE id=?", [id])?;
                continue;
            };
            if n >= 3 {
                tx.execute("UPDATE reminders SET state='failed',lease_until_utc=NULL,error_code='NOTIFY001' WHERE id=?",[id])?;
                continue;
            }
            tx.execute("UPDATE reminders SET state='processing',attempts=attempts+1,lease_until_utc=?,next_attempt_utc=NULL WHERE id=?",params![until,id])?;
            out.push(Claim {
                id,
                until,
                attempt: n + 1,
                title: if hide_titles { String::new() } else { t.title },
                kind: plan.kind,
            });
        }
        tx.commit()?;
        Ok(out)
    }
    pub fn settle(&mut self, claims: &[Claim], accepted: bool, now: DateTime<Utc>) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for c in claims {
            let ms = now.timestamp_millis();
            let (state, retry) = match (accepted, c.attempt) {
                (true, _) => ("requested", None),
                (false, 1) => ("scheduled", Some(ms + 60_000)),
                (false, 2) => ("scheduled", Some(ms + 300_000)),
                _ => ("failed", None),
            };
            tx.execute("UPDATE reminders SET state=?,requested_utc=?,next_attempt_utc=?,lease_until_utc=NULL,error_code=? WHERE id=? AND state='processing' AND lease_until_utc=? AND attempts=?",params![state,accepted.then_some(ms),retry,(!accepted).then_some("NOTIFY001"),c.id,c.until,c.attempt])?;
        }
        tx.commit()?;
        Ok(())
    }
}
