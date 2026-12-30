//! Explicit, non-discovering migration CLI.
//!
//! The CLI deliberately keeps all migration mechanics in `study-task-store`.
//! It adds path policy, stable error classes, independent target verification,
//! cancellation wiring, and a privacy-preserving report envelope.

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use study_task_store::{MigrationError, MigrationReport, inspect_legacy_database, migrate};

const APPLICATION_ID: i64 = 0x5354_4852;
const SCHEMA_VERSION: i64 = 1;
const PLATFORMS: &[&str] = &["windows", "linux", "android"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Operation {
    Check,
    Plan,
    Import,
    Verify,
    Restore,
}

impl Operation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Plan => "plan",
            Self::Import => "import",
            Self::Verify => "verify",
            Self::Restore => "restore",
        }
    }
}

#[derive(Debug)]
struct Args {
    operation: Operation,
    source: Option<PathBuf>,
    target: Option<PathBuf>,
    backup: Option<PathBuf>,
    source_platform: String,
}

#[derive(Debug, Serialize)]
struct ProtectionReport {
    protected_links_seen: u64,
    ciphertext_preserved: bool,
    decryptability: &'static str,
    sessions_in_backup: u64,
    sessions_excluded_from_backup: bool,
}

#[derive(Debug, Serialize)]
struct VerificationReport {
    valid: bool,
    schema_version: Option<i64>,
    application_id: Option<i64>,
    quick_check_ok: bool,
    foreign_key_violations: u64,
    table_counts: BTreeMap<String, u64>,
    platform_sessions: u64,
    sessions_excluded: bool,
}

#[derive(Debug, Serialize)]
struct CliReport {
    operation: &'static str,
    source_platform: String,
    planned: bool,
    protection: ProtectionReport,
    migration: Option<MigrationReport>,
    source_check: Option<MigrationReport>,
    target_verification: Option<VerificationReport>,
    backup_verification: Option<VerificationReport>,
}

#[derive(Debug)]
struct CliFailure {
    category: &'static str,
    exit_code: i32,
    message: &'static str,
}

impl CliFailure {
    const fn usage(message: &'static str) -> Self {
        Self {
            category: "usage",
            exit_code: 2,
            message,
        }
    }
    const fn precondition(message: &'static str) -> Self {
        Self {
            category: "path_precondition",
            exit_code: 3,
            message,
        }
    }
    const fn source(message: &'static str) -> Self {
        Self {
            category: "source_invalid",
            exit_code: 4,
            message,
        }
    }
    const fn target(message: &'static str) -> Self {
        Self {
            category: "target_verification",
            exit_code: 5,
            message,
        }
    }
    const fn cancelled() -> Self {
        Self {
            category: "cancelled",
            exit_code: 6,
            message: "migration cancelled",
        }
    }
    const fn internal() -> Self {
        Self {
            category: "internal",
            exit_code: 70,
            message: "migration operation failed",
        }
    }
}

fn main() {
    match run() {
        Ok(report) => {
            // JSON is the only normal output format. It is deliberately free of
            // paths and all task, link, account, cookie, and answer values.
            let mut out = io::BufWriter::new(io::stdout().lock());
            let _ = serde_json::to_writer_pretty(&mut out, &report);
            let _ = writeln!(out);
        }
        Err(failure) => {
            let mut out = io::BufWriter::new(io::stderr().lock());
            let _ = serde_json::to_writer(
                &mut out,
                &json!({
                    "error": { "category": failure.category, "message": failure.message }
                }),
            );
            let _ = writeln!(out);
            let _ = out.flush();
            std::process::exit(failure.exit_code);
        }
    }
}

fn run() -> Result<CliReport, CliFailure> {
    let args = parse_args(env::args().skip(1))?;
    validate_platform(&args.source_platform)?;

    match args.operation {
        Operation::Check => {
            let source = validate_source(
                args.source
                    .as_deref()
                    .ok_or(CliFailure::usage("--source is required"))?,
            )?;
            reject_unused_paths(&args, false)?;
            let report = inspect_legacy_database(&source).map_err(classify_source_error)?;
            Ok(report_envelope(
                args.operation,
                &args.source_platform,
                report,
                None,
                None,
                None,
                false,
            ))
        }
        Operation::Plan => {
            let source = validate_source(
                args.source
                    .as_deref()
                    .ok_or(CliFailure::usage("--source is required"))?,
            )?;
            let target = args
                .target
                .as_deref()
                .ok_or(CliFailure::usage("--target is required"))?;
            let backup = preflight_output_paths(&source, target, args.backup.as_deref())?;
            let report = inspect_legacy_database(&source).map_err(classify_source_error)?;
            // Path checks above are the complete write plan. No SQLite write or
            // destination creation occurs in this branch.
            let _ = backup;
            Ok(report_envelope(
                args.operation,
                &args.source_platform,
                report,
                None,
                None,
                None,
                true,
            ))
        }
        Operation::Import | Operation::Restore => {
            let source = validate_source(
                args.source
                    .as_deref()
                    .ok_or(CliFailure::usage("--source is required"))?,
            )?;
            let target = args
                .target
                .as_deref()
                .ok_or(CliFailure::usage("--target is required"))?;
            let backup = if args.operation == Operation::Restore {
                if args.backup.is_some() {
                    return Err(CliFailure::usage("restore does not accept --backup"));
                }
                None
            } else {
                args.backup.as_deref()
            };
            let backup = preflight_output_paths(&source, target, backup)?;
            let cancelled = install_cancellation_handler()?;
            // Import receives its source report from `migrate`, so inspection,
            // backup, and destination transfer all use one SQLite snapshot.
            // Restore has an additional read-only preflight because a recovery
            // artifact is required to contain no sessions before any write.
            let source_report = if args.operation == Operation::Restore {
                let report = inspect_legacy_database(&source).map_err(classify_source_error)?;
                if report.sessions_seen != 0 {
                    return Err(CliFailure::source(
                        "recovery backup contains platform sessions",
                    ));
                }
                Some(report)
            } else {
                None
            };
            // Only private, invocation-owned staging paths are passed to SQLite.
            // An output appearing after preflight must never be opened or deleted.
            let mut staged_target = StagedOutput::new(target)?;
            let mut staged_backup = backup.map(StagedOutput::new).transpose()?;
            let result = migrate(
                &source,
                &staged_target.path,
                staged_backup.as_ref().map(|v| v.path.as_path()),
                &|| cancelled.load(Ordering::Relaxed),
            );
            let migration = match result {
                Ok(report) => report,
                Err(error) => {
                    return Err(classify_store_error(error));
                }
            };
            if cancelled.load(Ordering::Relaxed) {
                return Err(CliFailure::cancelled());
            }
            let target_verification =
                match verify_database(&staged_target.path, args.operation == Operation::Restore) {
                    Ok(report) => report,
                    Err(failure) => {
                        return Err(failure);
                    }
                };
            let backup_verification = if let Some(staged) = &staged_backup {
                match verify_database(&staged.path, true) {
                    Ok(report) => Some(report),
                    Err(failure) => {
                        return Err(failure);
                    }
                }
            } else {
                None
            };
            if cancelled.load(Ordering::Relaxed) {
                return Err(CliFailure::cancelled());
            }
            if let Some(staged) = &mut staged_backup {
                staged.publish()?;
            }
            staged_target.publish()?;
            if cancelled.load(Ordering::Relaxed) {
                return Err(CliFailure::cancelled());
            }
            staged_target.keep = true;
            if let Some(staged) = &mut staged_backup {
                staged.keep = true;
            }
            let protection = ProtectionReport {
                protected_links_seen: migration.protected_links_seen,
                ciphertext_preserved: true,
                decryptability: decryptability(&args.source_platform),
                sessions_in_backup: backup_verification
                    .as_ref()
                    .map_or(0, |v| v.platform_sessions),
                sessions_excluded_from_backup: backup_verification
                    .as_ref()
                    .is_none_or(|v| v.sessions_excluded),
            };
            let source_check = source_report.unwrap_or_else(|| migration.clone());
            Ok(CliReport {
                operation: args.operation.as_str(),
                source_platform: args.source_platform,
                planned: false,
                protection,
                migration: Some(migration),
                source_check: Some(source_check),
                target_verification: Some(target_verification),
                backup_verification,
            })
        }
        Operation::Verify => {
            if args.backup.is_some() {
                return Err(CliFailure::usage("verify does not accept --backup"));
            }
            let target = args
                .target
                .as_deref()
                .ok_or(CliFailure::usage("--target is required"))?;
            let target = validate_existing_file(target, false)?;
            let verification = verify_database(&target, false)?;
            let decryptability = decryptability(&args.source_platform);
            Ok(CliReport {
                operation: args.operation.as_str(),
                source_platform: args.source_platform,
                planned: false,
                protection: ProtectionReport {
                    protected_links_seen: count_protected_links(&target)?,
                    ciphertext_preserved: true,
                    decryptability,
                    sessions_in_backup: 0,
                    sessions_excluded_from_backup: false,
                },
                migration: None,
                source_check: None,
                target_verification: Some(verification),
                backup_verification: None,
            })
        }
    }
}

fn parse_args<I>(args: I) -> Result<Args, CliFailure>
where
    I: IntoIterator<Item = String>,
{
    let mut it = args.into_iter();
    let operation = match it.next().as_deref() {
        Some("check") => Operation::Check,
        Some("plan") => Operation::Plan,
        Some("import") => Operation::Import,
        Some("verify") => Operation::Verify,
        Some("restore") | Some("recover") => Operation::Restore,
        Some("--help") | Some("-h") => return Err(CliFailure::usage(USAGE)),
        _ => return Err(CliFailure::usage(USAGE)),
    };
    let mut source = None;
    let mut target = None;
    let mut backup = None;
    let mut source_platform = None;
    while let Some(arg) = it.next() {
        let (key, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
        match key {
            "--source" => source = Some(PathBuf::from(next_value(&mut it, inline)?)),
            "--target" => target = Some(PathBuf::from(next_value(&mut it, inline)?)),
            "--backup" => backup = Some(PathBuf::from(next_value(&mut it, inline)?)),
            "--source-platform" => source_platform = Some(next_value(&mut it, inline)?),
            "--json" => {}
            _ => return Err(CliFailure::usage("unknown option")),
        }
    }
    Ok(Args {
        operation,
        source,
        target,
        backup,
        source_platform: source_platform
            .ok_or(CliFailure::usage("--source-platform is required"))?,
    })
}

fn next_value<I: Iterator<Item = String>>(
    it: &mut I,
    inline: Option<&str>,
) -> Result<String, CliFailure> {
    inline
        .map(str::to_owned)
        .or_else(|| it.next())
        .ok_or(CliFailure::usage("option value is required"))
}

const USAGE: &str = "usage: study-task-migrate <check|plan|import|verify|restore> [--source PATH] [--target PATH] [--backup PATH] --source-platform windows|linux|android";

fn validate_platform(platform: &str) -> Result<(), CliFailure> {
    PLATFORMS
        .contains(&platform)
        .then_some(())
        .ok_or(CliFailure::usage("unsupported --source-platform"))
}

fn validate_source(path: &Path) -> Result<PathBuf, CliFailure> {
    validate_existing_file(path, true).map_err(|_| {
        CliFailure::precondition(
            "source must be an existing regular file and must not be a symbolic link",
        )
    })
}

fn validate_existing_file(path: &Path, source: bool) -> Result<PathBuf, CliFailure> {
    let link_meta = fs::symlink_metadata(path).map_err(|_| {
        if source {
            CliFailure::precondition("source is not readable")
        } else {
            CliFailure::target("target is not readable")
        }
    })?;
    if link_meta.file_type().is_symlink() || !link_meta.is_file() {
        return Err(if source {
            CliFailure::precondition("source must be a regular file")
        } else {
            CliFailure::target("target must be a regular file")
        });
    }
    path.canonicalize().map_err(|_| {
        if source {
            CliFailure::precondition("source is not readable")
        } else {
            CliFailure::target("target is not readable")
        }
    })
}

fn reject_unused_paths(args: &Args, allow_backup: bool) -> Result<(), CliFailure> {
    if args.target.is_some() || (!allow_backup && args.backup.is_some()) {
        return Err(CliFailure::usage(
            "this operation does not accept the supplied output path",
        ));
    }
    Ok(())
}

fn preflight_output_paths<'a>(
    source: &'a Path,
    target: &'a Path,
    backup: Option<&'a Path>,
) -> Result<Option<&'a Path>, CliFailure> {
    let source_abs = absolute_lexical(source)?;
    let target_abs = absolute_lexical(target)?;
    if source_abs == target_abs {
        return Err(CliFailure::precondition("source and target must differ"));
    }
    ensure_new_file(target)?;
    if let Some(path) = backup {
        let backup_abs = absolute_lexical(path)?;
        if backup_abs == source_abs || backup_abs == target_abs {
            return Err(CliFailure::precondition(
                "source, target and backup must differ",
            ));
        }
        ensure_new_file(path)?;
    }
    Ok(backup)
}

fn ensure_new_file(path: &Path) -> Result<(), CliFailure> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(CliFailure::precondition(
                "output path must not be a symbolic link",
            ));
        }
        return Err(CliFailure::precondition("target or backup already exists"));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            return Err(CliFailure::precondition(
                "output parent directory does not exist",
            ));
        }
    }
    Ok(())
}

fn absolute_lexical(path: &Path) -> Result<PathBuf, CliFailure> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|_| CliFailure::precondition("cannot resolve path"))?
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

fn install_cancellation_handler() -> Result<Arc<AtomicBool>, CliFailure> {
    let flag = Arc::new(AtomicBool::new(false));
    let handler_flag = Arc::clone(&flag);
    ctrlc::set_handler(move || handler_flag.store(true, Ordering::Relaxed))
        .map_err(|_| CliFailure::internal())?;
    Ok(flag)
}

struct StagedOutput {
    _directory: tempfile::TempDir,
    path: PathBuf,
    destination: PathBuf,
    published: Option<same_file::Handle>,
    keep: bool,
}

impl StagedOutput {
    fn new(destination: &Path) -> Result<Self, CliFailure> {
        let destination = absolute_lexical(destination)?;
        let parent = destination.parent().ok_or_else(CliFailure::internal)?;
        let directory = tempfile::Builder::new()
            .prefix(".study-migrate-")
            .tempdir_in(parent)
            .map_err(|_| CliFailure::internal())?;
        let path = directory.path().join("database.db");
        Ok(Self {
            _directory: directory,
            path,
            destination,
            published: None,
            keep: false,
        })
    }

    fn publish(&mut self) -> Result<(), CliFailure> {
        let identity =
            same_file::Handle::from_path(&self.path).map_err(|_| CliFailure::internal())?;
        let path =
            tempfile::TempPath::try_from_path(&self.path).map_err(|_| CliFailure::internal())?;
        path.persist_noclobber(&self.destination)
            .map_err(|_| CliFailure::precondition("output changed while migrating"))?;
        self.published = Some(identity);
        Ok(())
    }
}

impl Drop for StagedOutput {
    fn drop(&mut self) {
        if !self.keep
            && self.published.as_ref().is_some_and(|owned| {
                same_file::Handle::from_path(&self.destination)
                    .is_ok_and(|current| *owned == current)
            })
        {
            let _ = fs::remove_file(&self.destination);
        }
    }
}

fn decryptability(platform: &str) -> &'static str {
    match platform {
        // DPAPI verification belongs to the Windows integration lane. This CLI
        // preserves bytes and never claims it can decrypt them.
        "windows" => "requires_same_user_windows_dpapi_verification",
        "linux" => "opaque_linux_ciphertext_requires_original_key",
        "android" => "opaque_android_ciphertext_requires_original_keystore",
        _ => "opaque_ciphertext",
    }
}

fn report_envelope(
    operation: Operation,
    platform: &str,
    report: MigrationReport,
    target_verification: Option<VerificationReport>,
    backup_verification: Option<VerificationReport>,
    migration: Option<MigrationReport>,
    planned: bool,
) -> CliReport {
    let source_check = Some(report.clone());
    let report_for_counts = migration.as_ref().unwrap_or(&report);
    CliReport {
        operation: operation.as_str(),
        source_platform: platform.to_owned(),
        planned,
        protection: ProtectionReport {
            protected_links_seen: report_for_counts.protected_links_seen,
            ciphertext_preserved: true,
            decryptability: decryptability(platform),
            sessions_in_backup: backup_verification
                .as_ref()
                .map_or(0, |v| v.platform_sessions),
            sessions_excluded_from_backup: backup_verification
                .as_ref()
                .is_none_or(|v| v.sessions_excluded),
        },
        migration,
        source_check,
        target_verification,
        backup_verification,
    }
}

fn classify_store_error(error: MigrationError) -> CliFailure {
    match error {
        MigrationError::Cancelled => CliFailure::cancelled(),
        MigrationError::SamePath => {
            CliFailure::precondition("source, target and backup must differ")
        }
        MigrationError::TargetNotEmpty => CliFailure::precondition("target is not empty"),
        MigrationError::MissingTable(_)
        | MigrationError::UnsupportedVersion(_)
        | MigrationError::InvalidSource(_) => {
            CliFailure::source("source failed migration validation")
        }
        MigrationError::Verification => CliFailure::target("migration verification failed"),
        MigrationError::Io(_) | MigrationError::Sqlite(_) => CliFailure::internal(),
    }
}

fn classify_source_error(error: MigrationError) -> CliFailure {
    match error {
        MigrationError::Cancelled => CliFailure::cancelled(),
        MigrationError::SamePath => {
            CliFailure::precondition("source, target and backup must differ")
        }
        MigrationError::TargetNotEmpty => CliFailure::precondition("target is not empty"),
        MigrationError::MissingTable(_)
        | MigrationError::UnsupportedVersion(_)
        | MigrationError::InvalidSource(_)
        | MigrationError::Io(_)
        | MigrationError::Sqlite(_) => CliFailure::source("source failed migration validation"),
        MigrationError::Verification => CliFailure::source("source failed migration validation"),
    }
}

fn count_protected_links(path: &Path) -> Result<u64, CliFailure> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| CliFailure::target("target cannot be opened read-only"))?;
    db.query_row(
        "SELECT count(*) FROM tasks WHERE protected_link IS NOT NULL",
        [],
        |row| row.get::<_, i64>(0),
    )
    .map(|n| n.max(0) as u64)
    .map_err(|_| CliFailure::target("target schema is invalid"))
}

fn verify_database(
    path: &Path,
    require_no_sessions: bool,
) -> Result<VerificationReport, CliFailure> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| CliFailure::target("target cannot be opened read-only"))?;
    let schema_version = db
        .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
        .ok();
    let application_id = db
        .pragma_query_value(None, "application_id", |row| row.get::<_, i64>(0))
        .ok();
    let quick_check_ok = db
        .pragma_query_value(None, "quick_check", |row| row.get::<_, String>(0))
        .map(|s| s == "ok")
        .unwrap_or(false);
    let mut table_counts = BTreeMap::new();
    for table in [
        "tasks",
        "settings",
        "platform_sessions",
        "reminders",
        "sync_runs",
        "sync_course_results",
    ] {
        let exists = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                [table],
                |row| row.get::<_, bool>(0),
            )
            .unwrap_or(false);
        if !exists {
            return Err(CliFailure::target("target schema is incomplete"));
        }
        let count = db
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|_| CliFailure::target("target schema is invalid"))?;
        table_counts.insert(table.to_owned(), count.max(0) as u64);
    }
    let platform_sessions = *table_counts.get("platform_sessions").unwrap_or(&0);
    let foreign_key_violations = match db.prepare("PRAGMA foreign_key_check") {
        Ok(mut statement) => match statement.query([]) {
            Ok(mut rows) => {
                let mut count = 0;
                loop {
                    match rows.next() {
                        Ok(Some(_)) => count += 1,
                        Ok(None) => break count,
                        Err(_) => break u64::MAX,
                    }
                }
            }
            Err(_) => u64::MAX,
        },
        Err(_) => u64::MAX,
    };
    let valid = schema_version == Some(SCHEMA_VERSION)
        && application_id == Some(APPLICATION_ID)
        && quick_check_ok
        && foreign_key_violations == 0
        && (!require_no_sessions || platform_sessions == 0);
    if !valid {
        return Err(CliFailure::target("target verification failed"));
    }
    Ok(VerificationReport {
        valid,
        schema_version,
        application_id,
        quick_check_ok,
        foreign_key_violations,
        table_counts,
        platform_sessions,
        sessions_excluded: require_no_sessions && platform_sessions == 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_created_after_preflight_is_preserved() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target.db");
        ensure_new_file(&target).unwrap();
        {
            let mut staged = StagedOutput::new(&target).unwrap();
            fs::write(&staged.path, b"our staged database").unwrap();
            fs::write(&target, b"other process").unwrap();
            assert!(staged.publish().is_err());
        }
        assert_eq!(fs::read(&target).unwrap(), b"other process");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_second_publish_rolls_back_only_the_owned_first_output() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target.db");
        let backup = directory.path().join("backup.db");
        {
            let mut first = StagedOutput::new(&backup).unwrap();
            let mut second = StagedOutput::new(&target).unwrap();
            fs::write(&first.path, b"backup").unwrap();
            fs::write(&second.path, b"target").unwrap();
            first.publish().unwrap();
            fs::write(&target, b"other process").unwrap();
            assert!(second.publish().is_err());
        }
        assert!(!backup.exists());
        assert_eq!(fs::read(&target).unwrap(), b"other process");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
