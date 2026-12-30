use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};
use study_task_domain::{
    DeadlineKind, Draft, Evidence, Kind, Plan, Source, State, Task, overrides,
};
use study_task_store::{BulkAction, CourseBatch, CourseStatus, Repository, SyncBatch, SyncInbox};
use tempfile::tempdir;

const RECOVERED: &str = "pta:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const TARGET: &str = "pta:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
const OTHER: &str = "pta:CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC";
const REVIEW: &str = "pta:DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD";
const MANUAL: &str = "pta:C6D9AA17574689FC81B12A32144756945EF423FC27DC4C3279DD3D336B6E3093";
const SET: &str = "pta:1111111111111111111111111111111111111111111111111111111111111111";

fn minute(n: i64) -> DateTime<Utc> {
    "2026-01-01T00:00:00Z".parse::<DateTime<Utc>>().unwrap() + TimeDelta::minutes(n)
}

fn settings() -> Value {
    // 手动课使保存修订从 7 变为 8，但没有改变自动同步的四门选课。
    json!({
        "Revision": 8, "PreviewSinceRevision": 7, "SelectionConfirmed": true,
        "RecordAllCourses": false, "HideUnselectedTasks": false,
        "SelectedCourseKeys": [RECOVERED, TARGET, OTHER, REVIEW, MANUAL],
        "PreviewPta": true, "PreviewAuto": true, "PreviewClasses": [RECOVERED, TARGET, OTHER, REVIEW],
        "PreviewNames": {(RECOVERED): "编译", (TARGET): "算法", (OTHER): "网络", (REVIEW): "图形"},
        "FutureSettings": {"labels": ["旧版", null]}
    })
}

// 固定 0.4.0 的字段名、枚举和覆盖位，避免用当前写入逻辑生成升级输入。
fn old_tasks() -> [(Value, &'static [u8]); 4] {
    [
        (
            json!({
                "Id": "manual", "Revision": 3, "Source": 0, "PlatformId": "pta",
                "Title": "手动练习", "CourseName": "复习", "State": 0, "Overrides": 0,
                "CreatedAtUtc": minute(2), "UpdatedAtUtc": minute(2), "PriorityOverride": 4,
                "DeadlineKind": 1, "DeadlineUtc": "2026-01-03T00:00:00Z",
                "Notes": "  保留手动备注  ", "FutureTask": {"tags": [1, null, "手动"]}
            }),
            b"\x00\xff\x01",
        ),
        (
            json!({
                "Id": "target", "Revision": 6, "Source": 8, "SourceKey": SET, "PlatformId": "pta",
                "RecordingCourseKey": TARGET, "CourseName": "算法", "Title": "自定标题",
                "PlatformTitle": "旧题集", "State": 0, "Overrides": 0x0100_0009, "PriorityOverride": null,
                "CreatedAtUtc": minute(0), "UpdatedAtUtc": minute(1), "CollectedAtUtc": minute(1),
                "PlatformObservedState": 0, "PlatformStateEvidence": "explicit",
                "PlatformStateObservedAtUtc": minute(1), "NeedsVerification": false,
                "DeadlineKind": 1, "DeadlineEvidence": 1, "DeadlineUtc": "2026-01-03T00:00:00Z",
                "Notes": "  原备注  ", "FutureTask": {"nested": [true, null, {"v": 42}]}
            }),
            b"\x00\xff\x02",
        ),
        (
            json!({
                "Id": "recovered", "Revision": 5, "Source": 8, "SourceKey": "pta:set-a",
                "PlatformId": "pta", "RecordingCourseKey": RECOVERED, "CourseName": "编译",
                "Title": "词法分析", "State": 0, "Overrides": 32, "PriorityOverride": 2,
                "CreatedAtUtc": minute(0), "UpdatedAtUtc": minute(2), "FutureTask": ["旧重试"],
                "DeadlineKind": 1, "DeadlineEvidence": 1, "DeadlineUtc": "2026-01-03T00:00:00Z"
            }),
            b"\x00\xff\x03",
        ),
        (
            json!({
                "Id": "review", "Revision": 2, "Source": 8, "SourceKey": "pta:set-d",
                "PlatformId": "pta", "RecordingCourseKey": REVIEW, "CourseName": "图形",
                "Title": "绘图", "State": 4, "NeedsVerification": true, "DeadlineKind": 2,
                "CreatedAtUtc": minute(0), "UpdatedAtUtc": minute(1), "PlatformStatusText": "待核对"
            }),
            b"\x00\xff\x04",
        ),
    ]
}

fn write_preview(path: &Path, tasks: &[(Value, &[u8])]) -> String {
    let db = Connection::open(path).unwrap();
    db.execute_batch(include_str!("../src/schema.sql")).unwrap();
    db.execute_batch(
        r#"PRAGMA application_id=0x53544852;
           PRAGMA user_version=1;
           PRAGMA foreign_keys=ON;
           INSERT INTO settings VALUES('preview:notify','true');
           INSERT INTO sync_runs VALUES
             ('full','pta',1767225600000,1767225660000,'partial',
              '{"selected":4,"read":4,"requests":11,"revision":7,"retry":false,"failed_stage":null,"future":17}',
              '网络异常'),
             ('retry','pta',1767225700000,1767225720000,'ok',
              '{"selected":1,"read":1,"requests":7,"revision":7,"retry":true,"failed_stage":null}',NULL);"#,
    )
    .unwrap();
    db.execute(
        "INSERT INTO settings VALUES('course-recording:pta',?)",
        [settings().to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO sync_course_results VALUES
           ('full',?1,'partial',1,0,'网络异常'), ('full',?2,'partial',2,1,'网络异常'),
           ('full',?3,'partial',0,0,'达到分页上限'), ('full',?4,'review',1,1,'状态或时间待核对'),
           ('retry',?1,'ok',1,1,NULL)",
        params![RECOVERED, TARGET, OTHER, REVIEW],
    )
    .unwrap();
    for (payload, bytes) in tasks {
        db.execute(
            "INSERT INTO tasks VALUES(json_extract(?1,'$.Id'),json_extract(?1,'$.Revision'),
                                      json_extract(?1,'$.SourceKey'),?1,?2)",
            params![payload.to_string(), bytes],
        )
        .unwrap();
    }
    // 固定旧版标识，三项有截止时间的任务各有临期、逾期提醒，另有一条已请求记录。
    db.execute_batch(
        "INSERT INTO reminders(id,task_id,kind,due_utc,deadline_utc) VALUES
          ('49A82F22D8F76702185E9FCC472DC84A13C05AF3B004593E32ACCB78A8C29B70','manual',1,1767312000000,1767398400000),
          ('CF149525CC0DAFB55BBA380DF9ADFB8D4D8CBB247A1E5D7C76C04DA0375408ED','manual',2,1767405600000,1767398400000),
          ('16B713A31044E2FD015FEE7B74B6E61B0A97E265A10128B0D747366D36366945','target',1,1767312000000,1767398400000),
          ('563D5AD94DB19A3891F02255EB44997232FB250694DADD795833B79353B05DCF','target',2,1767405600000,1767398400000),
          ('8EC54DA861055D60613EF9B27415F9F1CA3253A522C115216A0ACC5C9DE4F9FD','recovered',1,1767312000000,1767398400000),
          ('283019B9C9DCD043258A3A48A99544F209194E19D1E122795D93C1A71761849A','recovered',2,1767405600000,1767398400000);
         INSERT INTO reminders(id,task_id,kind,due_utc,state,requested_utc,attempts) VALUES
          ('1ADF02B06D1CFA3E7931D0594E2CBE3B1523D7F7731F2FE15DCF56A76D4682F2','target',0,1767225660000,'requested',1767225680000,1);",
    )
    .unwrap();
    old_reports(&db)
}

fn check_tasks(repo: &Repository, expected: &[(Value, &[u8])]) {
    let tasks = repo.list().unwrap();
    assert_eq!(tasks.len(), expected.len());
    for (fields, bytes) in expected {
        let id = fields["Id"].as_str().unwrap();
        let task = tasks.iter().find(|t| t.id == id).unwrap();
        assert!(!task.missing_from_platform());
        assert_eq!(repo.link(task).unwrap().as_deref(), Some(*bytes), "{id}");
        let actual = serde_json::to_value(task).unwrap();
        for (key, value) in fields.as_object().unwrap() {
            assert_eq!(actual.get(key), Some(value), "{id}.{key}");
        }
    }
}

fn check_inbox(repo: &Repository, retried: bool) -> SyncInbox {
    use CourseStatus::{Complete, Failed, Review};
    let inbox = repo.pta_inbox().unwrap();
    let sel = &inbox.selection;
    assert!(repo.selection().unwrap() == *sel);
    assert!(sel.automatic && repo.notifications().unwrap());
    assert_eq!(sel.revision, 8);
    assert_eq!(json!(sel.keys), settings()["PreviewClasses"]);
    let mut names = settings()["PreviewNames"].clone();
    if retried {
        names[TARGET] = json!("算法新版");
    }
    assert_eq!(json!(inbox.names), names);

    let run = inbox.latest.as_ref().unwrap();
    assert!(run.retry && run.issue.is_none() && run.failed_stage.is_none());
    assert_eq!((run.targeted, run.read), (1, 1));
    assert_eq!(run.finished, minute(if retried { 4 } else { 2 }));
    assert_eq!(
        (run.requests, run.saved),
        if retried { (8, 2) } else { (7, 1) }
    );
    assert_eq!(inbox.courses.len(), 4);
    let check = |key: &str, status, observed, saved, at, issue: Option<&str>| {
        let course = &inbox.courses[key];
        assert_eq!(
            (course.status, course.observed, course.saved),
            (status, observed, saved),
            "{key}"
        );
        assert_eq!(course.finished, minute(at), "{key}");
        assert_eq!(course.issue.as_deref(), issue, "{key}");
    };
    check(RECOVERED, Complete, 1, 1, 2, None);
    check(OTHER, Failed, 0, 0, 1, Some("达到分页上限"));
    check(REVIEW, Review, 1, 1, 1, Some("状态或时间待核对"));
    let mut failed = BTreeSet::from([OTHER.to_owned()]);
    if retried {
        check(TARGET, Complete, 2, 2, 4, None);
        assert!(inbox.retry(Some(TARGET)).is_none());
    } else {
        check(TARGET, Failed, 2, 1, 1, Some("网络异常"));
        failed.insert(TARGET.to_owned());
    }
    assert_eq!(inbox.retry(None).unwrap().keys(), &failed);
    assert!(inbox.retry(Some(MANUAL)).is_none());
    inbox
}

fn incoming(key: &str, title: &str) -> Task {
    let mut task = Task::manual(
        Draft {
            title: title.into(),
            platform_id: "pta".into(),
            course_name: "算法新版".into(),
            deadline_kind: DeadlineKind::None,
            ..Default::default()
        },
        minute(4),
    )
    .unwrap();
    task.source = Source::Pta;
    task.source_key = Some(key.into());
    task.recording_course_key = TARGET.into();
    task.observe(Some(State::Pending), "explicit", minute(4));
    task.metadata.insert("PlatformTitle".into(), json!(title));
    task.metadata
        .insert("CollectedAtUtc".into(), json!(minute(4)));
    task.metadata
        .insert("NeedsVerification".into(), json!(false));
    task
}

fn old_reports(db: &Connection) -> String {
    db.query_row(
        "SELECT json_group_array(json_array(s.id,s.platform_id,s.started_utc,s.finished_utc,
                 s.result,s.coverage,s.error_code,
                 c.course_key,c.result,c.observed_count,c.saved_count,c.error_code)
                 ORDER BY s.id,c.course_key)
         FROM sync_runs s JOIN sync_course_results c ON s.id=c.sync_run_id
         WHERE s.id IN ('full','retry')",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

fn check_database(path: &Path, reports: &str) {
    let db = Connection::open(path).unwrap();
    assert_eq!(old_reports(&db), reports);
    let scope: Vec<(i64, String)> = db
        .prepare(
            "SELECT json_extract(s.coverage,'$.revision'),c.course_key
             FROM sync_runs s LEFT JOIN sync_course_results c ON s.id=c.sync_run_id
             WHERE s.id NOT IN ('full','retry')",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(scope, [(8, TARGET.to_owned())]);
    let saved: String = db
        .query_row(
            "SELECT value FROM settings WHERE key='course-recording:pta'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut expected = settings();
    expected["PreviewNames"][TARGET] = json!("算法新版");
    assert_eq!(serde_json::from_str::<Value>(&saved).unwrap(), expected);
    let integrity: String = db
        .pragma_query_value(None, "integrity_check", |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    assert!(
        !db.prepare("PRAGMA foreign_key_check")
            .unwrap()
            .exists([])
            .unwrap()
    );
}

fn check_delivery(repo: &mut Repository) {
    let claims = repo.claim(minute(4)).unwrap();
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].kind, Kind::NewTask);
    assert_eq!(claims[0].title, "补回题集");
    repo.settle(&claims, true, minute(4)).unwrap();

    // 旧库中的三条临期提醒仍能按原计划领取，且使用本地标题。
    let due = minute(0) + TimeDelta::days(1);
    let claims = repo.claim(due).unwrap();
    assert_eq!(claims.len(), 3);
    assert!(claims.iter().all(|c| c.kind == Kind::DueSoon));
    let titles: BTreeSet<_> = claims.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, BTreeSet::from(["手动练习", "自定标题", "词法分析"]));
    repo.settle(&claims, true, due).unwrap();
}

#[test]
fn v04_reports_survive_bulk_priority_restart_and_scoped_retry() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("preview-0.4.0.db");
    let mut expected = old_tasks();
    let reports = write_preview(&path, &expected);

    let mut repo = Repository::open(&path).unwrap();
    check_inbox(&repo, false);
    check_tasks(&repo, &expected);
    let mut reminders = repo.delivery_states().unwrap();
    assert_eq!(reminders.len(), 7);
    assert_eq!(reminders.values().filter(|s| *s == "requested").count(), 1);
    let changed = repo
        .apply_bulk(
            &[("manual".into(), 3), ("target".into(), 6)],
            BulkAction::Priority(Some(1)),
            minute(3),
        )
        .unwrap();
    assert_eq!(changed.len(), 2);
    drop(repo);

    let mut repo = Repository::open(&path).unwrap();
    let inbox = check_inbox(&repo, false);
    let plan = inbox.retry(Some(TARGET)).unwrap();
    assert_eq!(plan.keys(), &BTreeSet::from([TARGET.to_owned()]));
    let saved = inbox.selection;
    assert!(repo.pta_request_current(&saved, Some(&plan)).unwrap());
    let [(manual, _), (target, _), ..] = &mut expected;
    manual["Revision"] = json!(4);
    target["Revision"] = json!(7);
    target["Overrides"] = json!(0x0100_0009 | overrides::PRIORITY);
    for fields in [manual, target] {
        fields["PriorityOverride"] = json!(1);
        fields["UpdatedAtUtc"] = json!(minute(3));
    }
    check_tasks(&repo, &expected);
    assert_eq!(repo.delivery_states().unwrap(), reminders);

    // 全量中只保存了两项中的一项。这次只补读目标课，已有项按来源键合并。
    let mut update = incoming(SET, "新题集");
    update.deadline_kind = DeadlineKind::Known;
    update.deadline_utc = Some(minute(0) + TimeDelta::days(2));
    update.deadline_evidence = Evidence::PlatformDate;
    let added = incoming("pta:set-b2", "补回题集");
    let notification = Plan::new_task(&added, minute(4));
    let added_payload = json!(added);
    let batch = SyncBatch {
        retry: Some(plan),
        requests: 8,
        courses: vec![CourseBatch {
            key: TARGET.into(),
            name: "算法新版".into(),
            observed: 2,
            membership_complete: true,
            rows: vec![(update, vec![9, 9]), (added, vec![0, 254, 5])],
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(
        repo.record_pta(&saved, &batch, minute(3), minute(4))
            .unwrap(),
        2
    );
    drop(repo);

    let mut repo = Repository::open(&path).unwrap();
    check_inbox(&repo, true);
    assert!(
        !repo
            .pta_request_current(&saved, batch.retry.as_ref())
            .unwrap()
    );
    let [_, (target, _), ..] = &mut expected;
    target["Revision"] = json!(8);
    target["CourseName"] = json!("算法新版");
    target["PlatformTitle"] = json!("新题集");
    for field in [
        "CollectedAtUtc",
        "UpdatedAtUtc",
        "PlatformStateObservedAtUtc",
    ] {
        target[field] = json!(minute(4));
    }
    let mut expected = Vec::from(expected);
    expected.push((added_payload, b"\x00\xfe\x05"));
    check_tasks(&repo, &expected);
    reminders.insert(notification.id, "scheduled".into());
    assert_eq!(repo.delivery_states().unwrap(), reminders);
    check_delivery(&mut repo);
    drop(repo);
    check_database(&path, &reports);
}
