use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn legacy(path: &Path, malformed: bool) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "PRAGMA user_version=1;
         CREATE TABLE tasks(id TEXT PRIMARY KEY,revision INTEGER NOT NULL CHECK(revision>0),source_key TEXT,payload TEXT NOT NULL,protected_link BLOB);
         CREATE TABLE settings(key TEXT,value TEXT);
         CREATE TABLE platform_sessions(platform_id TEXT,protected_cookies BLOB,saved_utc INTEGER,checked_utc INTEGER,state TEXT);
         CREATE TABLE reminders(id TEXT,task_id TEXT,kind INTEGER,due_utc INTEGER,deadline_utc INTEGER,state TEXT,requested_utc INTEGER,lease_until_utc INTEGER,next_attempt_utc INTEGER,attempts INTEGER,error_code TEXT);
         CREATE TABLE sync_runs(id TEXT,platform_id TEXT,started_utc INTEGER,finished_utc INTEGER,result TEXT,coverage TEXT,error_code TEXT);
         CREATE TABLE sync_course_results(sync_run_id TEXT,course_key TEXT,result TEXT,read_count INTEGER,saved_count INTEGER,error_code TEXT);",
    )
    .unwrap();
    let payload = if malformed {
        "not-json".to_owned()
    } else {
        json!({
            "Id": "task-1",
            "Revision": 1,
            "Source": 8,
            "SourceKey": "opaque-key",
            "Title": "private title should never be printed",
            "PlatformId": "pta",
            "State": 0,
            "DeadlineKind": 0,
            "DeadlineEvidence": 0,
            "BeginUtc": null,
            "DeadlineUtc": null,
            "CreatedAtUtc": "2026-12-01T00:00:00Z",
            "UpdatedAtUtc": "2026-12-01T00:00:00Z",
            "Overrides": 512,
            "FutureField": {"private": "value"}
        })
        .to_string()
    };
    db.execute(
        "INSERT INTO tasks VALUES('task-1',1,'opaque-key',?1,X'00FF01')",
        params![payload],
    )
    .unwrap();
    db.execute(
        "INSERT INTO settings VALUES('private-setting','private-value')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO platform_sessions VALUES('pta',X'00FF41',123,456,'expired')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO reminders VALUES('reminder-1','task-1',1,10,20,'scheduled',NULL,NULL,NULL,0,NULL)",
        [],
    )
    .unwrap();
}

fn invoke(
    operation: &str,
    source: Option<&Path>,
    target: Option<&Path>,
    backup: Option<&Path>,
) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_study-task-migrate"));
    command.arg(operation).arg("--source-platform").arg("linux");
    if let Some(source) = source {
        command.arg("--source").arg(source);
    }
    if let Some(target) = target {
        command.arg("--target").arg(target);
    }
    if let Some(backup) = backup {
        command.arg("--backup").arg(backup);
    }
    command.output().unwrap()
}

fn json_stdout(output: &std::process::Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout is not JSON: {error}; stderr={}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

#[test]
fn plan_is_a_real_process_and_does_not_write() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("legacy.db");
    let target = dir.path().join("planned.db");
    let backup = dir.path().join("planned-backup.db");
    legacy(&source, false);
    let before = fs::read(&source).unwrap();
    let output = invoke("plan", Some(&source), Some(&target), Some(&backup));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&source).unwrap(), before);
    assert!(!target.exists());
    assert!(!backup.exists());
    let report = json_stdout(&output);
    assert_eq!(report["planned"], true);
    assert!(
        !output
            .stdout
            .windows(b"private".len())
            .any(|w| w == b"private")
    );
}

#[test]
fn import_verifies_target_and_backup_without_sessions_then_restores() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("legacy.db");
    let target = dir.path().join("target.db");
    let backup = dir.path().join("backup.db");
    let restored = dir.path().join("restored.db");
    legacy(&source, false);
    let before = fs::read(&source).unwrap();
    let output = invoke("import", Some(&source), Some(&target), Some(&backup));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&source).unwrap(), before);
    assert!(target.is_file());
    assert!(backup.is_file());
    let report = json_stdout(&output);
    assert_eq!(report["backup_verification"]["platform_sessions"], 0);
    assert_eq!(report["protection"]["ciphertext_preserved"], true);
    assert!(
        !output
            .stdout
            .windows(b"private".len())
            .any(|w| w == b"private")
    );

    let output = invoke("verify", None, Some(&target), None);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(json_stdout(&output)["target_verification"]["valid"], true);

    let output = invoke("restore", Some(&backup), Some(&restored), None);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(restored.is_file());
}

#[test]
fn malformed_source_is_redacted_and_failed_import_cleans_outputs() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("legacy.db");
    let target = dir.path().join("target.db");
    let backup = dir.path().join("backup.db");
    legacy(&source, true);
    let output = invoke("import", Some(&source), Some(&target), Some(&backup));
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["category"], "source_invalid");
    assert!(!target.exists());
    assert!(!backup.exists());
    assert!(
        !output
            .stderr
            .windows(b"private".len())
            .any(|w| w == b"private")
    );
}

#[test]
fn existing_target_is_never_overwritten() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("legacy.db");
    let target = dir.path().join("target.db");
    legacy(&source, false);
    fs::write(&target, b"sentinel").unwrap();
    let output = invoke("import", Some(&source), Some(&target), None);
    assert!(!output.status.success());
    assert_eq!(fs::read(&target).unwrap(), b"sentinel");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["category"], "path_precondition");
}

#[cfg(unix)]
#[test]
fn symlink_source_is_rejected() {
    let dir = tempdir().unwrap();
    let real = dir.path().join("legacy.db");
    let link = dir.path().join("legacy-link.db");
    legacy(&real, false);
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let output = invoke("check", Some(&link), None, None);
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["category"], "path_precondition");
}

#[test]
fn hard_link_output_is_rejected_without_touching_source() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("legacy.db");
    let target = dir.path().join("hard-link.db");
    legacy(&source, false);
    let before = fs::read(&source).unwrap();
    fs::hard_link(&source, &target).unwrap();
    let output = invoke("import", Some(&source), Some(&target), None);
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["category"], "path_precondition");
    assert_eq!(fs::read(&source).unwrap(), before);
}
