//! SQLite storage for explicitly selected development databases only.
mod migration;
mod repository;
pub use migration::*;
pub use repository::*;
use rusqlite::{Connection, OpenFlags, Result, TransactionBehavior};
use std::path::Path;
use study_task_domain::{DeadlineKind, Evidence, Source, State, Task, overrides};

const SCHEMA_VERSION: i64 = 1;
const APPLICATION_ID: i64 = 0x53544852; // STHR. The legacy store also uses user_version=1.

pub fn open_development_database(path: impl AsRef<Path>) -> Result<Connection> {
    let mut db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;
    db.pragma_update(None, "foreign_keys", true)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let app: i64 = tx.pragma_query_value(None, "application_id", |r| r.get(0))?;
    if version == 0
        && app == 0
        && !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master)", [], |r| {
            r.get::<_, bool>(0)
        })?
    {
        tx.execute_batch(include_str!("schema.sql"))?;
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    } else if version != SCHEMA_VERSION || app != APPLICATION_ID {
        return Err(rusqlite::Error::InvalidQuery);
    }
    // STHR v1 databases start tracking changes on the next write, without backfill.
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS task_events (
            task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
            revision INTEGER NOT NULL CHECK (revision > 0),
            event TEXT NOT NULL,
            PRIMARY KEY (task_id, revision)
        ) WITHOUT ROWID;",
    )?;
    if !healthy(&tx)? {
        return Err(rusqlite::Error::InvalidQuery);
    }
    tx.commit()?;
    Ok(db)
}

fn healthy(db: &Connection) -> Result<bool> {
    db.pragma_query_value(None, "quick_check", |r| Ok(r.get::<_, String>(0)? == "ok"))
}

fn decode_task(row: &rusqlite::Row<'_>) -> Result<Option<Task>> {
    let json: String = row.get("payload")?;
    let Ok(mut t) = serde_json::from_str::<Task>(&json) else {
        return Ok(None);
    };
    let valid = !t.id.is_empty()
        && t.id == row.get::<_, String>("id")?
        && t.revision > 0
        && i64::from(t.revision) == row.get::<_, i64>("revision")?
        && t.source_key == row.get::<_, Option<String>>("source_key")?
        && !t
            .metadata
            .keys()
            .any(|k| k.eq_ignore_ascii_case("Link") || k.eq_ignore_ascii_case("LinkIssue"));
    if !valid {
        return Ok(None);
    }
    repair_pta_preview(&mut t);
    Ok(Some(t))
}

// Keep a compatible date editable and explicitly confirmable. Unknown evidence
// excludes it from both usable_deadline() and trusted_deadline().
fn retire_pta_deadline(t: &mut Task) {
    t.deadline_evidence = Evidence::Unknown;
    if let Some((_, end)) = t.begin_utc.zip(t.deadline_utc).filter(|(b, d)| b > d) {
        t.metadata
            .insert("PtaPreviousDeadlineUtc".into(), serde_json::json!(end));
        t.deadline_utc = None;
    }
    if t.deadline_utc.is_none() {
        t.deadline_kind = DeadlineKind::Unknown;
    }
}

// 0.4 updated these two preview strings even when it retained stale typed
// values. Correct the decoded view only, including when checking a queued claim.
fn repair_pta_preview(t: &mut Task) {
    if t.source != Source::Pta || t.platform_id != "pta" || t.source_key.is_none() {
        return;
    }
    let Some(review) = t
        .metadata
        .get("NeedsVerification")
        .and_then(|v| v.as_bool())
    else {
        return;
    };
    let inverted = t.begin_utc.zip(t.deadline_utc).is_some_and(|(b, d)| b > d);
    if !review && !inverted {
        return;
    }
    let text = |key: &str| t.metadata.get(key).and_then(|v| v.as_str());
    let Some((window, basis)) = text("DisplayedTimeText").and_then(|s| s.rsplit_once(" · 依据 "))
    else {
        return;
    };
    let Some((_, exam)) = text("PlatformStatusText").and_then(|s| s.rsplit_once(" · 答卷 "))
    else {
        return;
    };
    if !window.contains(" · 个人截止 ")
        || !matches!(
            basis,
            "待核对" | "无截止" | "exam.endAt" | "problemSet.endAt"
        )
        || !exam.contains(" · ended ")
    {
        return;
    }
    let unknown_time = basis == "待核对";
    // An unsupported set can still say END. Only a prior observation predating
    // this collection, or incompatible raw status, invalidates a completion.
    if review && t.state == State::Completed && t.overrides & overrides::STATE == 0 {
        let stale = text("CollectedAtUtc")
            .and_then(|s| s.parse::<chrono::DateTime<chrono::Utc>>().ok())
            .zip(t.platform_state_observed_at_utc)
            .is_some_and(|(collected, observed)| {
                observed < collected && collected <= t.updated_at_utc
            });
        if exam != "END · ended true" || stale {
            t.state = State::NeedsReview;
        }
    }
    if t.overrides & overrides::DEADLINE == 0 {
        if inverted || unknown_time {
            retire_pta_deadline(t);
        }
    } else if inverted && t.overrides & overrides::BEGIN == 0 {
        t.begin_utc = None;
    }
    if inverted {
        t.metadata
            .insert("NeedsVerification".into(), serde_json::json!(true));
    }
}
