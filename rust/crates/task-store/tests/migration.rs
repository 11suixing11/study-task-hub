use rusqlite::{Connection, params};
use serde_json::json;
use std::{cell::Cell, fs, path::Path};
use study_task_store::*;
use tempfile::tempdir;

// Independent v1 fixture, including deliberately relaxed source constraints for negative cases.
fn fixture(path: &Path, n: usize) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch("PRAGMA user_version=1;
    CREATE TABLE tasks(id TEXT PRIMARY KEY,revision INTEGER NOT NULL CHECK(revision>0),source_key TEXT,payload TEXT NOT NULL,protected_link BLOB);
    CREATE TABLE settings(key TEXT,value TEXT);
    CREATE TABLE platform_sessions(platform_id TEXT,protected_cookies BLOB,saved_utc INTEGER,checked_utc INTEGER,state TEXT);
    CREATE TABLE reminders(id TEXT,task_id TEXT,kind INTEGER,due_utc INTEGER,deadline_utc INTEGER,state TEXT,requested_utc INTEGER,lease_until_utc INTEGER,next_attempt_utc INTEGER,attempts INTEGER,error_code TEXT);
    INSERT INTO settings VALUES('future-setting','private-setting');
    INSERT INTO platform_sessions VALUES('pta',X'00FF41',123,456,'expired');
    INSERT INTO reminders VALUES('r','0',1,10,20,'processing',NULL,31,32,3,'NOTIFY001'),('orphan','missing',2,0,NULL,'scheduled',NULL,NULL,NULL,0,NULL);").unwrap();
    for i in 0..n {
        let key = (i >= 2).then(|| format!("private-key-{i}"));
        let payload = json!({"Id":i.to_string(),"Revision":3,"SourceKey":key,"Source":i%9,"State":i%5,
            "Title":"private-title","PlatformId":"pta","Overrides": i%512,"FutureField":{"nested":["private-extra"]},
            "https://private.local/secret":"hidden","DeadlineKind":if i%4==0 {0}else{1},"DeadlineEvidence":i%4,
            "DeadlineUtc":if i%4==0 {None}else{Some("2027-01-01T08:00:00+08:00")},
            "CreatedAtUtc":"2026-11-10T17:30:00.1234567+08:00","UpdatedAtUtc":"2026-11-11T00:00:00Z"});
        db.execute(
            "INSERT INTO tasks VALUES(?1,3,?2,?3,?4)",
            params![
                i.to_string(),
                key,
                payload.to_string(),
                if i % 2 == 0 {
                    Some(vec![0u8, 255, 1])
                } else {
                    None
                }
            ],
        )
        .unwrap();
    }
    db
}
fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn all_masks_sources_and_states_round_trip_without_leaks() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("source.db");
    let dst = dir.path().join("dev.db");
    drop(fixture(&src, 512));
    let before = fs::read(&src).unwrap();
    let report = migrate_legacy_database(&src, &dst).unwrap();
    assert_eq!(
        (
            report.tasks_seen,
            report.tasks_imported,
            report.protected_links_seen
        ),
        (512, 512, 256)
    );
    assert_eq!(
        (
            report.settings_imported,
            report.sessions_imported,
            report.reminders_imported,
            report.orphan_reminders
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(report.unknown_payload_fields, 1024);
    assert_eq!(report.unknown_payload_field_names, ["FutureField"]);
    assert!(!report.to_json().to_string().contains("private"));
    assert_eq!(fs::read(&src).unwrap(), before);
    let db = open_development_database(&dst).unwrap();
    db.execute("ATTACH ?1 AS original", [src.to_str().unwrap()])
        .unwrap();
    for table in ["tasks", "settings", "platform_sessions", "reminders"] {
        let diff:i64=db.query_row(&format!("SELECT count(*) FROM (SELECT * FROM original.{table} EXCEPT SELECT * FROM main.{table})"),[],|r|r.get(0)).unwrap();
        assert_eq!(diff, i64::from(table == "reminders"));
    }
    assert_eq!(
        db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(Repository::open(&dst).unwrap().list().unwrap().len(), 512);
}

#[test]
fn backup_excludes_sessions_and_can_restore_after_cancel() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("source");
    let dst = dir.path().join("dev");
    let backup = dir.path().join("backup");
    drop(fixture(&src, 3));
    let polls = Cell::new(0);
    let result = migrate(&src, &dst, Some(&backup), &|| {
        polls.set(polls.get() + 1);
        polls.get() == 11
    });
    assert!(matches!(result, Err(MigrationError::Cancelled)));
    assert_eq!(count(&open_development_database(&dst).unwrap(), "tasks"), 0);
    let report = migrate_legacy_database(&backup, &dst).unwrap();
    assert_eq!(
        (
            report.tasks_imported,
            report.sessions_seen,
            report.reminders_imported
        ),
        (3, 0, 1)
    );
}

#[test]
fn malformed_payloads_and_duplicate_keys_fail_before_writes() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("source");
    let dst = dir.path().join("dev");
    fixture(&src,7).execute_batch("UPDATE tasks SET payload='broken' WHERE id='0';
        UPDATE tasks SET payload=json_set(payload,'$.State',10) WHERE id='1';
        UPDATE tasks SET source_key='private-key-3',payload=json_set(payload,'$.SourceKey','private-key-3') WHERE id='2';
        UPDATE tasks SET payload=json_set(payload,'$.Revision',9) WHERE id='3';
        UPDATE tasks SET payload=json_set(payload,'$.Link','private-link') WHERE id='4';
        UPDATE tasks SET payload=json_remove(payload,'$.CreatedAtUtc') WHERE id='5';
        UPDATE tasks SET payload=json_set(payload,'$.CollectedAtUtc','invalid') WHERE id='6';").unwrap();
    let report = inspect_legacy_database(&src).unwrap();
    assert_eq!(
        (
            report.invalid_payloads,
            report.invalid_timestamps,
            report.duplicate_source_keys
        ),
        (5, 2, 1)
    );
    assert!(matches!(
        migrate_legacy_database(&src, &dst),
        Err(MigrationError::InvalidSource(_))
    ));
    assert!(!dst.exists());
}

#[test]
fn unsupported_versions_missing_tables_and_failed_integrity_are_distinct() {
    let d = tempdir().unwrap();
    let src = d.path().join("old");
    let dst = d.path().join("target");
    let db = fixture(&src, 1);
    db.execute_batch("PRAGMA user_version=2").unwrap();
    assert!(matches!(
        inspect_legacy_database(&src),
        Err(MigrationError::UnsupportedVersion(2))
    ));
    db.execute_batch("PRAGMA user_version=0").unwrap();
    assert_eq!(
        inspect_legacy_database(&src).unwrap().source_version,
        Some(0)
    );
    db.execute_batch("DROP TABLE reminders").unwrap();
    assert!(matches!(
        inspect_legacy_database(&src),
        Err(MigrationError::MissingTable("reminders"))
    ));
    // Leave an unreachable page in this disposable database. CHECK constraints
    // alone are not reliably checked by SQLite on a read-only connection.
    let broken = d.path().join("broken");
    fixture(&broken,1).execute_batch("CREATE TABLE unused(x);PRAGMA writable_schema=ON; DELETE FROM sqlite_master WHERE name='unused'; PRAGMA writable_schema=OFF;").unwrap();
    assert_eq!(
        inspect_legacy_database(&broken).unwrap().errors,
        ["quick_check_failed"]
    );
    assert!(migrate_legacy_database(&broken, &dst).is_err());
    assert!(!dst.exists());
}
#[test]
fn refuses_legacy_write_same_path_and_repeated_import() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("source");
    let dst = dir.path().join("dev");
    drop(fixture(&src, 2));
    let before = fs::read(&src).unwrap();
    assert!(open_development_database(&src).is_err());
    assert!(matches!(
        migrate_legacy_database(&src, &src),
        Err(MigrationError::SamePath)
    ));
    migrate_legacy_database(&src, &dst).unwrap();
    assert!(matches!(
        migrate_legacy_database(&src, &dst),
        Err(MigrationError::TargetNotEmpty)
    ));
    assert_eq!(before, fs::read(&src).unwrap());
}
#[test]
fn late_constraint_error_rolls_back_all_tables() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("source");
    let dst = dir.path().join("dev");
    fixture(&src, 3)
        .execute_batch("INSERT INTO platform_sessions SELECT * FROM platform_sessions")
        .unwrap();
    assert!(migrate_legacy_database(&src, &dst).is_err());
    let db = open_development_database(&dst).unwrap();
    for table in ["tasks", "settings", "reminders", "platform_sessions"] {
        assert_eq!(count(&db, table), 0);
    }
}
#[test]
fn imported_edits_keep_unknown_fields_link_and_session_bytes() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("source");
    let dst = dir.path().join("dev");
    drop(fixture(&src, 3));
    migrate_legacy_database(&src, &dst).unwrap();
    let mut repo = Repository::open(&dst).unwrap();
    let updated = repo
        .change(
            "2",
            3,
            Change::SetState(study_task_domain::State::Pending),
            chrono::Utc::now(),
        )
        .unwrap();
    assert_eq!(updated.revision, 4);
    assert_eq!(
        updated.metadata["FutureField"]["nested"][0],
        "private-extra"
    );
    let db = open_development_database(&dst).unwrap();
    assert!(db.query_row("SELECT protected_link=X'00FF01' AND json_extract(payload,'$.Overrides')=130 FROM tasks WHERE id='2'",[],|r|r.get::<_,bool>(0)).unwrap());
    assert!(
        db.query_row(
            "SELECT protected_cookies=X'00FF41' FROM platform_sessions",
            [],
            |r| r.get::<_, bool>(0)
        )
        .unwrap()
    );
}

#[test]
fn interrupted_backup_is_never_published_and_existing_files_are_safe() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("source");
    let dst = dir.path().join("target");
    let backup = dir.path().join("backup");
    drop(fixture(&src, 3));
    let polls = Cell::new(0);
    let result = migrate(&src, &dst, Some(&backup), &|| {
        polls.set(polls.get() + 1);
        polls.get() == 6
    });
    assert!(matches!(result, Err(MigrationError::Cancelled)));
    assert!(!backup.exists());
    fs::write(&backup, b"previous").unwrap();
    assert!(migrate(&src, &dst, Some(&backup), &|| false).is_err());
    assert_eq!(fs::read(&backup).unwrap(), b"previous");
    assert_eq!(count(&open_development_database(&dst).unwrap(), "tasks"), 0);
}
