use crate::{decode_task, healthy, open_development_database};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params_from_iter};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MigrationReport {
    pub source_version: Option<i64>,
    pub tasks_seen: u64,
    pub tasks_imported: u64,
    pub settings_seen: u64,
    pub settings_imported: u64,
    pub reminders_seen: u64,
    pub reminders_imported: u64,
    pub orphan_reminders: u64,
    pub sessions_seen: u64,
    pub sessions_imported: u64,
    pub protected_links_seen: u64,
    pub invalid_payloads: u64,
    pub unknown_payload_fields: u64,
    pub unknown_payload_field_names: Vec<String>,
    pub duplicate_source_keys: u64,
    pub invalid_timestamps: u64,
    pub errors: Vec<String>,
}

impl MigrationReport {
    pub fn to_json(&self) -> Value {
        serde_json::json!(self)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error("SQLite operation failed")]
    Sqlite(#[from] rusqlite::Error),
    #[error("database file operation failed")]
    Io(#[from] std::io::Error),
    #[error("source, backup and target must differ")]
    SamePath,
    #[error("missing legacy table {0}")]
    MissingTable(&'static str),
    #[error("unsupported schema version {0}")]
    UnsupportedVersion(i64),
    #[error("legacy data failed validation")]
    InvalidSource(Box<MigrationReport>),
    #[error("target is not empty")]
    TargetNotEmpty,
    #[error("import verification failed")]
    Verification,
    #[error("migration cancelled")]
    Cancelled,
}
type Result<T> = std::result::Result<T, MigrationError>;
const KNOWN_PAYLOAD_FIELDS: &[&str] = &[
    "Id",
    "Revision",
    "Source",
    "SourceKey",
    "Title",
    "PlatformId",
    "CourseName",
    "RecordingCourseKey",
    "State",
    "DeadlineKind",
    "BeginUtc",
    "DeadlineUtc",
    "DeadlineEvidence",
    "AutomaticMetadataVersion",
    "PlatformListTimeText",
    "PlatformListTimeObservedAtUtc",
    "AutomaticWindowText",
    "ProgressPercent",
    "ScoreText",
    "Notes",
    "PriorityOverride",
    "PlatformTitle",
    "PlatformStatusText",
    "PlatformStateEvidence",
    "PlatformObservedState",
    "PlatformStateObservedAtUtc",
    "PlatformAttentionToken",
    "PlatformAttentionAcknowledgedToken",
    "AutomaticStatusExplanation",
    "CollectedLearningEvidence",
    "CollectedNavigationKey",
    "DisplayedTimeText",
    "DetailTimeText",
    "DetailCollectedAtUtc",
    "DetailCheckedAtUtc",
    "CreatedAtUtc",
    "UpdatedAtUtc",
    "CollectedAtUtc",
    "Overrides",
];

const TASKS: &str = "id,revision,source_key,payload,protected_link";
const SETTINGS: &str = "key,value";
const SESSIONS: &str = "platform_id,protected_cookies,saved_utc,checked_utc,state";
const REMINDERS: &str = "id,task_id,kind,due_utc,deadline_utc,state,requested_utc,lease_until_utc,next_attempt_utc,attempts,error_code";

fn legacy_connection(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.pragma_update(None, "trusted_schema", false)?;
    Ok(db)
}

fn inspect_connection(db: &Connection, cancelled: &dyn Fn() -> bool) -> Result<MigrationReport> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if !(0..=1).contains(&version) {
        return Err(MigrationError::UnsupportedVersion(version));
    }
    let mut report = MigrationReport {
        source_version: Some(version),
        ..Default::default()
    };
    if !healthy(db)? {
        report.errors.push("quick_check_failed".into());
        return Ok(report);
    }
    for (table, cols) in [
        ("tasks", TASKS),
        ("settings", SETTINGS),
        ("platform_sessions", SESSIONS),
        ("reminders", REMINDERS),
    ] {
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(MigrationError::MissingTable(table));
        }
        db.prepare(&format!("SELECT {cols} FROM {table} LIMIT 0"))?;
    }
    let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0).map(|n| n as u64));
    report.settings_seen = count("SELECT count(*) FROM settings")?;
    report.sessions_seen = count("SELECT count(*) FROM platform_sessions")?;
    report.reminders_seen = count("SELECT count(*) FROM reminders")?;
    report.orphan_reminders = count(
        "SELECT count(*) FROM reminders r WHERE NOT EXISTS (SELECT 1 FROM tasks t WHERE t.id=r.task_id)",
    )?;
    report.protected_links_seen =
        count("SELECT count(*) FROM tasks WHERE protected_link IS NOT NULL")?;
    report.duplicate_source_keys =
        count("SELECT count(source_key)-count(DISTINCT source_key) FROM tasks")?;
    let mut names = BTreeSet::new();
    let mut stmt = db.prepare("SELECT id,revision,source_key,payload FROM tasks")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if cancelled() {
            return Err(MigrationError::Cancelled);
        }
        report.tasks_seen += 1;
        if decode_task(row)?.is_none() {
            report.invalid_payloads += 1;
        }
        if let Ok(Value::Object(map)) =
            serde_json::from_str::<Value>(&row.get::<_, String>("payload")?)
        {
            for key in map
                .keys()
                .filter(|k| !KNOWN_PAYLOAD_FIELDS.contains(&k.as_str()))
            {
                report.unknown_payload_fields += 1;
                // Arbitrary map keys can contain URLs or other sensitive data.
                if names.len() < 64
                    && key.len() <= 64
                    && key.starts_with(|c: char| c.is_ascii_alphabetic())
                    && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    names.insert(key.clone());
                }
            }
            for key in KNOWN_PAYLOAD_FIELDS.iter().filter(|k| k.ends_with("Utc")) {
                let v = map.get(*key).unwrap_or(&Value::Null);
                if v.is_null() && !matches!(*key, "CreatedAtUtc" | "UpdatedAtUtc") {
                    continue;
                }
                if v.as_str()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .is_none()
                {
                    report.invalid_timestamps += 1;
                }
            }
        }
    }
    report.unknown_payload_field_names = names.into_iter().collect();
    if report.invalid_payloads != 0 {
        report.errors.push("invalid_payload".into());
    }
    if report.invalid_timestamps != 0 {
        report.errors.push("invalid_timestamp".into());
    }
    if report.duplicate_source_keys != 0 {
        report.errors.push("duplicate_source_key".into());
    }
    Ok(report)
}

pub fn inspect_legacy_database(path: impl AsRef<Path>) -> Result<MigrationReport> {
    let mut db = legacy_connection(path.as_ref())?;
    let tx = db.transaction()?;
    inspect_connection(&tx, &|| false)
}

pub fn migrate_legacy_database(
    source: impl AsRef<Path>,
    target: impl AsRef<Path>,
) -> Result<MigrationReport> {
    migrate(source.as_ref(), target.as_ref(), None, &|| false)
}

/// The optional recovery database is created exclusively and excludes platform sessions.
/// All reads, including verification and backup, share the same SQLite snapshot.
pub fn migrate(
    source: &Path,
    target: &Path,
    backup: Option<&Path>,
    cancelled: &dyn Fn() -> bool,
) -> Result<MigrationReport> {
    if cancelled() {
        return Err(MigrationError::Cancelled);
    }
    if target.try_exists()? && source.canonicalize()? == target.canonicalize()? {
        return Err(MigrationError::SamePath);
    }
    let mut db = legacy_connection(source)?;
    let snapshot = db.transaction()?;
    let mut report = inspect_connection(&snapshot, cancelled)?;
    if !report.errors.is_empty() {
        return Err(MigrationError::InvalidSource(Box::new(report)));
    }
    let mut dest = open_development_database(target)?;
    let tx = dest.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for table in [
        "tasks",
        "settings",
        "platform_sessions",
        "reminders",
        "sync_runs",
        "sync_course_results",
    ] {
        if tx.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table})"), [], |r| {
            r.get::<_, bool>(0)
        })? {
            return Err(MigrationError::TargetNotEmpty);
        }
    }
    if let Some(path) = backup {
        // Publish only after verification. A cancelled backup must never look restorable.
        let parent = path.parent().ok_or(MigrationError::SamePath)?;
        let staged = tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
        let mut backup_db = open_development_database(&staged)?;
        let backup_tx = backup_db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transfer(&snapshot, &backup_tx, &mut report.clone(), false, cancelled)?;
        backup_tx.commit()?;
        drop(backup_db);
        staged.persist_noclobber(path).map_err(|e| e.error)?;
    }
    transfer(&snapshot, &tx, &mut report, true, cancelled)?;
    if cancelled() {
        return Err(MigrationError::Cancelled);
    }
    tx.commit()?;
    Ok(report)
}

fn transfer(
    src: &Connection,
    dst: &Connection,
    report: &mut MigrationReport,
    sessions: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    // Only fixed schema identifiers enter the SQL. Bind each value with its original SQLite type.
    for (table, cols, expected, imported) in [
        (
            "tasks",
            TASKS,
            report.tasks_seen,
            &mut report.tasks_imported,
        ),
        (
            "settings",
            SETTINGS,
            report.settings_seen,
            &mut report.settings_imported,
        ),
        (
            "reminders",
            REMINDERS,
            report.reminders_seen - report.orphan_reminders,
            &mut report.reminders_imported,
        ),
        (
            "platform_sessions",
            SESSIONS,
            report.sessions_seen,
            &mut report.sessions_imported,
        ),
    ] {
        if table == "platform_sessions" && !sessions {
            continue;
        }
        let condition = if table == "reminders" {
            "WHERE EXISTS(SELECT 1 FROM tasks t WHERE t.id=reminders.task_id)"
        } else {
            ""
        };
        let mut select = src.prepare(&format!("SELECT {cols} FROM {table} {condition}"))?;
        let n = select.column_count();
        let placeholders = vec!["?"; n].join(",");
        let mut insert = dst.prepare(&format!(
            "INSERT INTO {table}({cols}) VALUES({placeholders})"
        ))?;
        let mut rows = select.query([])?;
        while let Some(row) = rows.next()? {
            if cancelled() {
                return Err(MigrationError::Cancelled);
            }
            let values = (0..n)
                .map(|i| row.get::<_, rusqlite::types::Value>(i))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            *imported += insert.execute(params_from_iter(values))? as u64;
        }
        let actual: u64 = dst.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
            r.get::<_, i64>(0)
        })? as u64;
        if *imported != expected || actual != expected {
            return Err(MigrationError::Verification);
        }
    }
    if !healthy(dst)? || dst.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(MigrationError::Verification);
    }
    Ok(())
}
