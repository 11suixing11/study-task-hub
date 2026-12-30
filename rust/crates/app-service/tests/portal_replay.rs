use chrono::{TimeZone, Utc};
use serde_json::{Value, json};
use std::cell::Cell;
use study_task_app::{
    Protect,
    portal::{Report, home, key, run},
};
use study_task_domain::{Source, State};
use study_task_store::{Selection, StoreError};
use url::Url;

const SEALED: &[u8] = &[7, 3, 1];

struct Vault<'a>(Cell<Option<&'a str>>);

impl Protect for Vault<'_> {
    fn seal(&self, address: &str) -> Result<Vec<u8>, StoreError> {
        assert!(self.0.take() == Some(address), "保护了非预期链接");
        Ok(SEALED.to_vec())
    }

    fn open(&self, _: &[u8]) -> Result<String, StoreError> {
        panic!("同步不应解封链接")
    }
}

// 每一步只允许读取指定的列表页，任务链接只能交给 Protect。
fn replay(
    id: &str,
    selection: Option<&Selection>,
    pages: Vec<(&str, &str, Value)>,
    link: Option<&str>,
) -> Result<Report, &'static str> {
    let vault = Vault(Cell::new(link));
    let mut pages = pages.into_iter();
    let result = run(id, selection, &vault, |url, mode| {
        let (expected, kind, page) = pages.next().expect("发生额外请求");
        let expected = Url::parse(expected).expect("预期地址无效");
        assert!(
            url == expected.as_str() && mode == kind,
            "列表请求不符合预期"
        );
        Ok(page)
    });
    assert_eq!(pages.len(), 0);
    assert!(vault.0.get().is_none(), "未保护任务链接");
    result
}

fn courses(id: &str) -> [String; 2] {
    let url = Url::parse(home(id).expect("缺少平台首页")).expect("首页地址无效");
    let origin = url.origin().ascii_serialization();
    [101, 202].map(|n| format!("{origin}/course/{n}"))
}

fn catalog(first: &str, second: &str) -> Value {
    json!({"status":"ok", "rows":[
        {"name":"测试课程甲", "url":first},
        {"name":"测试课程乙", "url":second}
    ], "next":"", "sections":[]})
}

fn tasks(link: &str) -> Value {
    json!({"status":"ok", "rows":[{
        "title":"测试作业", "url":link, "state":"未提交",
        "begin":"2027-01-01 08:00:00", "deadline":"2027-01-02 08:00:00"
    }], "next":"", "sections":[]})
}

fn selected(key: &str) -> Selection {
    Selection {
        keys: [key.to_owned()].into(),
        ..Default::default()
    }
}

#[test]
fn seven_portals_return_only_selected_tasks() -> Result<(), &'static str> {
    for (id, source) in [
        ("chaoxing", Source::Chaoxing),
        ("yuketang", Source::RainClassroom),
        ("changjiang", Source::RainClassroom),
        ("mooc", Source::Mooc),
        ("xuetang", Source::Xuetang),
        ("zhihuishu", Source::Zhihuishu),
        ("ucampus", Source::Ucampus),
    ] {
        let start = home(id).expect("缺少平台首页");
        let [course, other] = courses(id);
        let link = format!("{course}/homework/5");
        let list = catalog(&course, &other);
        let preview = replay(id, None, vec![(start, "courses", list.clone())], None)?;
        let course_key = key(id, "course", &course);
        assert_eq!(preview.batch.requests, 1);
        assert_eq!(preview.catalog.len(), 2);
        assert!(preview.catalog[&course_key] == "测试课程甲");
        assert!(preview.catalog[&key(id, "course", &other)] == "测试课程乙");
        assert!(preview.batch.courses.is_empty() && preview.batch.issue.is_none());

        let report = replay(
            id,
            Some(&selected(&course_key)),
            vec![(start, "courses", list), (&course, "tasks", tasks(&link))],
            Some(&link),
        )?;
        let batch = report.batch;
        assert!(batch.issue.is_none());
        assert_eq!(batch.requests, 2);
        assert_eq!(batch.courses.len(), 1);
        let result = &batch.courses[0];
        assert!(result.key == course_key && result.name == "测试课程甲");
        assert!(result.issue.is_none());
        // 可见列表不足以断定历史任务已消失。
        assert!(!result.membership_complete);
        assert_eq!(result.observed, 1);
        assert_eq!(result.rows.len(), 1);
        let (task, sealed) = &result.rows[0];
        assert!(sealed.as_slice() == SEALED);
        assert!(task.source == source && task.recording_course_key == course_key);
        assert!(task.platform_id == id && task.course_name == result.name);
        assert!(task.title == "测试作业");
        assert!(task.state == State::Pending);
        assert!(task.begin_utc == Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).single());
        assert!(task.trusted_deadline() == Utc.with_ymd_and_hms(2027, 1, 2, 0, 0, 0).single());
        assert!(task.source_key.as_ref() == Some(&key(id, &course_key, &link)));
        assert!(
            !json!(task).to_string().contains("https://"),
            "任务中出现明文链接"
        );
    }
    Ok(())
}

#[test]
fn rain_classrooms_scope_even_identical_links_by_platform() -> Result<(), &'static str> {
    let id = "changjiang";
    let start = home(id).expect("缺少平台首页");
    let [course, other] = courses(id);
    let scope = key("yuketang", "course", &course);
    let link = format!("{course}/homework/5");
    assert!(scope != key(id, "course", &course));
    assert!(key("yuketang", &scope, &link) != key(id, &scope, &link));
    let report = replay(
        id,
        Some(&selected(&scope)),
        vec![(start, "courses", catalog(&course, &other))],
        None,
    )?;
    assert_eq!(report.batch.courses.len(), 1);
    let missing = &report.batch.courses[0];
    assert!(missing.key == scope && missing.issue.is_some() && missing.rows.is_empty());
    Ok(())
}

#[test]
fn incomplete_catalog_never_counts_as_an_empty_list() {
    let id = "chaoxing";
    let start = home(id).expect("缺少平台首页");
    let read = |page| replay(id, None, vec![(start, "courses", page)], None);
    for status in ["login", "blocked", "pending", "unknown", "limit"] {
        assert!(read(json!({"status":status, "rows":[]})).is_err());
    }
    assert!(read(json!({"status":"ok"})).is_err());
    let empty = read(json!({"status":"ok", "rows":[]})).expect("应接受明确空目录");
    assert!(empty.catalog.is_empty() && empty.batch.issue.is_none());
}

#[test]
fn unrecognized_task_state_requires_review() -> Result<(), &'static str> {
    let id = "xuetang";
    let start = home(id).expect("缺少平台首页");
    let [course, other] = courses(id);
    let link = format!("{course}/homework/5");
    let mut page = tasks(&link);
    page["rows"][0]["state"] = json!("未识别状态");
    let report = replay(
        id,
        Some(&selected(&key(id, "course", &course))),
        vec![
            (start, "courses", catalog(&course, &other)),
            (&course, "tasks", page),
        ],
        Some(&link),
    )?;
    let result = &report.batch.courses[0];
    assert!(result.issue.is_some());
    let task = &result.rows[0].0;
    assert!(task.state == State::NeedsReview && task.needs_verification());
    assert!(task.platform_observed_state.is_none());
    Ok(())
}

#[test]
fn incomplete_second_course_preserves_first_course() -> Result<(), &'static str> {
    let id = "mooc";
    let start = home(id).expect("缺少平台首页");
    let mut urls = courses(id);
    // 目录顺序与选课集合顺序一致，确保失败发生在成功之后。
    urls.sort_by_key(|url| key(id, "course", url));
    let [first, second] = urls;
    let link = format!("{first}/homework/5");
    let good = key(id, "course", &first);
    let bad = key(id, "course", &second);
    let selection = Selection {
        keys: [good.clone(), bad.clone()].into(),
        ..Default::default()
    };
    // An expired login invalidates the whole read, even if the preceding course succeeded.
    let expired = replay(
        id,
        Some(&selection),
        vec![
            (start, "courses", catalog(&first, &second)),
            (&first, "tasks", tasks(&link)),
            (&second, "tasks", json!({"status":"login", "rows":[]})),
        ],
        Some(&link),
    );
    assert!(matches!(expired, Err("需要重新登录")));
    for failure in [
        json!({"status":"unknown", "rows":[]}),
        json!({"status":"limit", "rows":[]}),
        json!({"status":"ok", "rows":[], "next":format!("{second}/homework/5")}),
    ] {
        let report = replay(
            id,
            Some(&selection),
            vec![
                (start, "courses", catalog(&first, &second)),
                (&first, "tasks", tasks(&link)),
                (&second, "tasks", failure),
            ],
            Some(&link),
        )?;
        assert!(report.batch.issue.is_none());
        let results = &report.batch.courses;
        assert_eq!(results.len(), 2);
        let saved = results.iter().find(|c| c.key == good).expect("缺少成功课");
        assert!(saved.issue.is_none());
        assert_eq!(saved.rows.len(), 1);
        assert!(saved.rows[0].1.as_slice() == SEALED);
        let failed = results.iter().find(|c| c.key == bad).expect("缺少失败课");
        assert!(!failed.membership_complete && failed.issue.is_some());
        assert!(failed.rows.is_empty());
    }
    Ok(())
}
