use chrono::{NaiveDate, Utc};
use rusqlite::Connection;
use serde_json::{Value, json};
use study_task_domain::{DeadlineKind, Draft, Filter, Sort, State, StatusFilter, TimeFilter};
use study_task_store::{Repository, SavedFilter, StoreError, open_development_database};
use tempfile::tempdir;

const KEY: &str = "preview:saved-filters";

fn raw_setting(db: &Connection, key: &str) -> String {
    db.query_row("SELECT value FROM settings WHERE key=?1", [key], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn previous_preview_starts_empty_and_restores_an_applicable_filter_after_restart() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("preview.db");
    let db = open_development_database(&path).unwrap();
    db.execute_batch(
        "INSERT INTO settings VALUES('preview:notify','true'),
         ('course-recording:pta','{\"Revision\":7}'),('other','untouched')",
    )
    .unwrap();
    let mut repo = Repository::open(&path).unwrap();
    assert!(repo.saved_filters().unwrap().is_empty());
    let count: i64 = db
        .query_row("SELECT count(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 3);
    let now = "2028-02-28T09:00:00Z".parse().unwrap();
    let task = repo
        .create(
            Draft {
                title: "期末测验".into(),
                platform_id: "pta".into(),
                course_name: "算法".into(),
                score_text: "A+".into(),
                deadline_kind: DeadlineKind::Known,
                deadline_utc: Some("2028-02-29T23:59:59Z".parse().unwrap()),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    let day = NaiveDate::from_ymd_opt(2028, 2, 29);
    let filter = Filter {
        status: StatusFilter::Exact(State::Pending),
        time: TimeFilter::Custom(day, day),
        sort: Sort::Deadline,
        platform: "pta".into(),
        course_key: task.course_key(),
        search: "  期末  算法\tpTa A+ ".into(),
    };
    repo.save_filter(" \u{3000}期末复习\t", &filter).unwrap();
    drop(repo);
    drop(db);

    let mut repo = Repository::open(&path).unwrap();
    let entries = repo.saved_filters().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "期末复习");
    assert!(entries[0].filter == filter);
    let tasks = repo.list().unwrap();
    let found = entries[0].filter.apply(&tasks, now, &Utc);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, task.id);
    repo.delete_filter(&entries[0]).unwrap();
    assert!(repo.notifications().unwrap());
    let db = open_development_database(&path).unwrap();
    assert_eq!(
        raw_setting(&db, "course-recording:pta"),
        r#"{"Revision":7}"#
    );
    assert_eq!(raw_setting(&db, "other"), "untouched");
    drop(repo);
    let repo = Repository::open(&path).unwrap();
    assert!(repo.saved_filters().unwrap().is_empty());
    assert_eq!(repo.list().unwrap()[0].id, task.id);
}

#[test]
fn all_modes_and_open_date_bounds_round_trip_in_insertion_order() {
    let mut repo = Repository::open(":memory:").unwrap();
    let first = NaiveDate::from_ymd_opt(1, 1, 1);
    let last = NaiveDate::from_ymd_opt(9999, 12, 31);
    let times = [
        TimeFilter::All,
        TimeFilter::Today,
        TimeFilter::Next7Days,
        TimeFilter::Next30Days,
        TimeFilter::Overdue,
        TimeFilter::Next24Hours,
        TimeFilter::NoDeadline,
        TimeFilter::Unknown,
        TimeFilter::Custom(first, None),
        TimeFilter::Custom(None, last),
        TimeFilter::Custom(first, last),
    ];
    let states = [
        StatusFilter::All,
        StatusFilter::Active,
        StatusFilter::Exact(State::Pending),
        StatusFilter::Exact(State::Completed),
        StatusFilter::Exact(State::Ignored),
        StatusFilter::Exact(State::Returned),
        StatusFilter::Exact(State::NeedsReview),
    ];
    let sorts = [Sort::Priority, Sort::Deadline, Sort::Updated];
    let mut expected = Vec::new();
    for (i, time) in times.into_iter().enumerate() {
        let name = format!("筛选 {i}");
        let filter = Filter {
            status: states[i % states.len()],
            time,
            sort: sorts[i % sorts.len()],
            course_key: format!("mooc:{}", "af".repeat(32)),
            ..Default::default()
        };
        repo.save_filter(&name, &filter).unwrap();
        expected.push(SavedFilter { name, filter });
    }
    assert!(repo.saved_filters().unwrap() == expected);
}

#[test]
fn windows_merge_additions_and_reject_stale_deletion_even_after_name_reuse() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("preview.db");
    let mut a = Repository::open(&path).unwrap();
    let mut b = Repository::open(&path).unwrap();
    let original = Filter::default();
    a.save_filter("作业", &original).unwrap();
    let stale = a.saved_filters().unwrap().remove(0);
    let replacement = Filter {
        sort: Sort::Updated,
        ..Default::default()
    };
    assert!(matches!(
        b.save_filter(" 作业 ", &replacement),
        Err(StoreError::Conflict)
    ));
    b.save_filter("另一组", &original).unwrap();
    assert_eq!(a.saved_filters().unwrap().len(), 2);
    b.delete_filter(&stale).unwrap();
    assert!(matches!(a.delete_filter(&stale), Err(StoreError::Conflict)));
    b.save_filter("作业", &replacement).unwrap();
    assert!(matches!(a.delete_filter(&stale), Err(StoreError::Conflict)));
    let current = a.saved_filters().unwrap();
    assert_eq!(current.len(), 2);
    assert_eq!(current[0].name, "另一组");
    assert_eq!(current[1].name, "作业");
    assert!(current[1].filter == replacement);
    a.delete_filter(&current[1]).unwrap();
    assert!(b.saved_filters().unwrap() == current[..1]);
}

#[test]
fn unicode_limits_are_inclusive_and_deleting_releases_one_slot() {
    let mut repo = Repository::open(":memory:").unwrap();
    let name = "📚".repeat(24);
    let mut filter = Filter {
        search: "📖".repeat(200),
        ..Default::default()
    };
    for bad in ["", " \u{3000}\t", "甲\0乙", &format!("{name}甲")] {
        assert!(repo.save_filter(bad, &filter).is_err());
    }
    repo.save_filter(&format!("  {name} "), &filter).unwrap();
    let saved = repo.saved_filters().unwrap().remove(0);
    assert_eq!(saved.name, name);
    assert!(saved.filter == filter);
    filter.search.push('字');
    assert!(repo.save_filter("过长", &filter).is_err());
    for i in 1..12 {
        repo.save_filter(&i.to_string(), &saved.filter).unwrap();
    }
    let full = repo.saved_filters().unwrap();
    assert_eq!(full.len(), 12);
    assert!(repo.save_filter("超限", &saved.filter).is_err());
    assert!(repo.saved_filters().unwrap() == full);
    repo.delete_filter(&saved).unwrap();
    repo.save_filter("补位", &saved.filter).unwrap();
    assert_eq!(repo.saved_filters().unwrap().len(), 12);
}

#[test]
fn invalid_date_ranges_platforms_and_course_keys_are_rejected_before_writing() {
    let mut repo = Repository::open(":memory:").unwrap();
    let day = NaiveDate::from_ymd_opt(2028, 2, 29);
    for time in [
        TimeFilter::Custom(None, None),
        TimeFilter::Custom(day, NaiveDate::from_ymd_opt(2028, 2, 28)),
        TimeFilter::Custom(NaiveDate::from_ymd_opt(0, 1, 1), None),
        TimeFilter::Custom(None, NaiveDate::from_ymd_opt(10000, 1, 1)),
    ] {
        let filter = Filter {
            time,
            ..Default::default()
        };
        assert!(repo.save_filter("日期", &filter).is_err());
    }
    for (platform, course_key) in [
        ("other", String::new()),
        ("pta", "pta:short".into()),
        ("pta", format!("pta:{}", "x".repeat(64))),
        ("pta", format!("mooc:{}", "A".repeat(64))),
        ("", format!("unknown:{}", "B".repeat(64))),
    ] {
        let filter = Filter {
            platform: platform.into(),
            course_key,
            ..Default::default()
        };
        assert!(repo.save_filter("课程", &filter).is_err());
    }
    assert!(repo.saved_filters().unwrap().is_empty());
}

#[test]
fn corrupt_settings_block_only_presets_and_are_never_replaced_or_echoed() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("preview.db");
    let mut repo = Repository::open(&path).unwrap();
    let filter = Filter {
        search: "仅用于测试的检索词".into(),
        ..Default::default()
    };
    repo.save_filter("原有", &filter).unwrap();
    let saved = repo.saved_filters().unwrap().remove(0);
    let db = open_development_database(&path).unwrap();
    let raw = raw_setting(&db, KEY);
    let valid: Value = serde_json::from_str(&raw).unwrap();
    let entry = &valid[0];
    let mut corrupt = vec![
        String::new(),
        "[".into(),
        "null".into(),
        "{}".into(),
        "[{}]".into(),
        json!([entry, entry]).to_string(),
        format!("[{}]", " ".repeat(65536)),
    ];
    for (field, value) in [
        ("time", json!({"Custom": ["2027-02-29", null]})),
        ("time", json!({"Custom": ["2028-2-09", null]})),
        ("time", json!({"Custom": [null, null]})),
        ("time", json!({"Custom": ["2028-03-01", "2028-02-29"]})),
        ("time", json!({"Custom": [null, "0000-01-01"]})),
        ("status", json!({"Exact": 255})),
        ("platform", json!("unknown")),
        ("course_key", json!("pta:bad")),
        ("sort", json!(filter.search)),
        ("search", json!("长".repeat(201))),
        ("future_field", json!(true)),
    ] {
        let mut invalid = valid.clone();
        invalid[0]["filter"][field] = value;
        corrupt.push(invalid.to_string());
    }
    let mut oversized = Vec::new();
    for i in 0..13 {
        let mut item = entry.clone();
        item["name"] = json!(format!("第{i}组"));
        oversized.push(item);
    }
    corrupt.push(json!(oversized).to_string());
    for name in [" ", " 未规范 ", &"长".repeat(25)] {
        let mut invalid = valid.clone();
        invalid[0]["name"] = json!(name);
        corrupt.push(invalid.to_string());
    }

    for bad in corrupt {
        db.execute(
            "UPDATE settings SET value=?1 WHERE key=?2",
            [bad.as_str(), KEY],
        )
        .unwrap();
        let Err(error) = repo.saved_filters() else {
            panic!("损坏的常用筛选不应被当作有效设置");
        };
        assert!(matches!(error, StoreError::InvalidData));
        assert!(!format!("{error} {error:?}").contains(&filter.search));
        assert!(repo.save_filter("新增", &filter).is_err());
        assert!(repo.delete_filter(&saved).is_err());
        assert!(raw_setting(&db, KEY) == bad);
    }
    // SQLite's TEXT affinity still permits a blob containing otherwise valid JSON.
    db.execute(
        "UPDATE settings SET value=CAST(?1 AS BLOB) WHERE key=?2",
        [raw.as_str(), KEY],
    )
    .unwrap();
    assert!(matches!(repo.saved_filters(), Err(StoreError::InvalidData)));
    assert!(repo.save_filter("新增", &filter).is_err());
    assert!(repo.delete_filter(&saved).is_err());
    drop(repo);
    let mut repo = Repository::open(&path).unwrap();
    repo.set_notifications(true).unwrap();
    assert!(repo.notifications().unwrap());
    let task = repo
        .create(
            Draft {
                title: "仍可保存任务".into(),
                platform_id: "pta".into(),
                ..Default::default()
            },
            Utc::now(),
        )
        .unwrap();
    assert_eq!(repo.list().unwrap()[0].id, task.id);
    assert!(repo.saved_filters().is_err());
    let bytes: Vec<u8> = db
        .query_row("SELECT value FROM settings WHERE key=?1", [KEY], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(bytes == raw.as_bytes());
    db.execute(
        "UPDATE settings SET value=?1 WHERE key=?2",
        [raw.as_str(), KEY],
    )
    .unwrap();
    assert!(repo.saved_filters().unwrap() == [saved]);
}

#[test]
fn failed_save_and_delete_roll_back_the_whole_write_transaction() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("preview.db");
    let mut repo = Repository::open(&path).unwrap();
    repo.set_notifications(true).unwrap();
    repo.save_filter("保留", &Filter::default()).unwrap();
    let saved = repo.saved_filters().unwrap().remove(0);
    let db = open_development_database(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_filter BEFORE UPDATE ON settings
         WHEN NEW.key='preview:saved-filters' BEGIN
           UPDATE settings SET value='false' WHERE key='preview:notify';
           SELECT RAISE(FAIL,'test');
         END;",
    )
    .unwrap();
    assert!(repo.save_filter("新建", &Filter::default()).is_err());
    assert!(repo.notifications().unwrap());
    assert!(repo.delete_filter(&saved).is_err());
    assert!(repo.notifications().unwrap());
    assert!(repo.saved_filters().unwrap() == [saved]);
}
