use super::{Course, Row, allowed, key, times};
use chrono::{DateTime, Utc};
use serde_json::json;
use study_task_domain::{DeadlineKind, Draft, Evidence, State, Task};
use study_task_store::portal_source;

pub fn state(raw: &str) -> Option<State> {
    // 只认完整标签。截止、提交中等提示不能证明个人已完成。
    match raw.trim() {
        "未完成"
        | "待完成"
        | "未提交"
        | "待提交"
        | "未交"
        | "未做"
        | "未作答"
        | "未开始"
        | "进行中"
        | "待办"
        | "逾期"
        | "已逾期"
        | "逾期未交"
        | "逾期未提交"
        | "逾期未完成"
        | "超时未交"
        | "已截止未交"
        | "未提交（逾期）"
        | "未完成（逾期）" => Some(State::Pending),
        "已完成"
        | "已提交"
        | "已交"
        | "已补交"
        | "逾期已交"
        | "逾期已提交"
        | "逾期提交"
        | "已提交（逾期）"
        | "待批改"
        | "待批阅"
        | "已批改"
        | "已批阅"
        | "已评分" => Some(State::Completed),
        "打回" | "已打回" | "被打回" | "退回" | "已退回" | "被退回" | "已驳回" | "打回重做"
        | "退回重做" | "退回修改" | "需重做" | "需重交" | "待重交" | "需重新提交" => {
            Some(State::Returned)
        }
        _ => None,
    }
}

pub fn task(
    id: &str,
    course: &Course,
    row: &Row,
    now: DateTime<Utc>,
) -> Result<Task, &'static str> {
    let source = portal_source(id).ok_or("未知平台")?;
    if !allowed(id, &row.url) {
        return Err("任务链接无效或超出平台范围");
    }
    // 列表字段若混入地址，不能随原文写入明文元数据。
    if [&row.title, &row.state, &row.begin, &row.deadline]
        .iter()
        .any(|text| text.contains("://"))
    {
        return Err("任务文本包含链接");
    }
    let observed = state(&row.state);
    let (begin_utc, deadline_utc, deadline_kind) = times(&row.begin, &row.deadline);
    let review = observed.is_none()
        || deadline_kind == DeadlineKind::Unknown
        || (!row.begin.trim().is_empty() && begin_utc.is_none());
    let mut task = Task::manual(
        Draft {
            title: row.title.clone(),
            platform_id: id.into(),
            course_name: course.name.clone(),
            begin_utc,
            deadline_utc,
            deadline_kind,
            ..Default::default()
        },
        now,
    )
    .map_err(|_| "任务名称或时间无效")?;
    task.source = source;
    task.source_key = Some(key(id, &course.key, &row.url));
    task.recording_course_key.clone_from(&course.key);
    task.state = State::NeedsReview;
    task.observe(observed, "explicit", now);
    if deadline_kind == DeadlineKind::Known {
        task.deadline_evidence = Evidence::PlatformDate;
    }
    let window = format!("开放 {} · 截止 {}", row.begin, row.deadline);
    task.metadata.extend([
        ("PlatformTitle".into(), json!(row.title)),
        ("PlatformStatusText".into(), json!(row.state)),
        ("DisplayedTimeText".into(), json!(window)),
        ("CollectedAtUtc".into(), json!(now)),
        ("NeedsVerification".into(), json!(review)),
    ]);
    Ok(task)
}

#[cfg(test)]
mod tests {
    use super::*;
    use study_task_domain::Source;

    const ID: &str = "chaoxing";

    fn sample() -> (Course, Row) {
        let url = "https://mooc1.chaoxing.com/course/42";
        let course = Course {
            key: key(ID, "course", url),
            name: "示例课程".into(),
            url: url.into(),
        };
        let row = Row {
            title: "示例任务".into(),
            url: "https://mooc1.chaoxing.com/work/view?id=6".into(),
            state: " 已提交 ".into(),
            begin: "2027-03-01 08:00".into(),
            deadline: "2027-03-02 18:30".into(),
        };
        (course, row)
    }

    #[test]
    fn labels_require_an_unambiguous_result() {
        for (label, expected) in [
            ("未完成", State::Pending),
            ("已完成", State::Completed),
            ("未提交", State::Pending),
            (" 已提交 ", State::Completed),
            ("逾期未交", State::Pending),
            ("逾期已提交", State::Completed),
            ("未提交（逾期）", State::Pending),
            ("已提交（逾期）", State::Completed),
            ("被打回", State::Returned),
            ("已退回", State::Returned),
        ] {
            assert_eq!(state(label), Some(expected));
        }
        for label in ["", "已截止", "提交中", "未完成或已完成", "已提交状态未知"]
        {
            assert_eq!(state(label), None);
        }
    }

    #[test]
    fn preserves_list_evidence_without_links_or_inferred_progress() {
        let (course, row) = sample();
        let now = DateTime::UNIX_EPOCH;
        let t = task(ID, &course, &row, now).unwrap();
        assert_eq!(t.source, Source::Chaoxing);
        assert_eq!(t.platform_id, ID);
        assert_eq!(t.recording_course_key, course.key);
        assert_eq!(t.source_key, Some(key(ID, &course.key, &row.url)));
        assert_eq!(t.state, State::Completed);
        assert_eq!(t.platform_observed_state, Some(State::Completed));
        assert_eq!(t.platform_state_evidence, "explicit");
        assert_eq!(t.platform_state_observed_at_utc, Some(now));
        assert_eq!(t.progress_percent, None);
        assert_eq!(t.deadline_evidence, Evidence::PlatformDate);
        assert!(t.trusted_deadline().is_some());
        assert!(!t.needs_verification());
        assert_eq!(t.metadata["PlatformTitle"], row.title);
        assert_eq!(t.metadata["PlatformStatusText"], row.state);
        assert_eq!(t.metadata["CollectedAtUtc"], json!(now));
        let window = t.metadata["DisplayedTimeText"].as_str().unwrap();
        assert!(window.contains(&row.begin) && window.contains(&row.deadline));
        assert!(!json!(t.metadata).to_string().contains("https:"));
    }

    #[test]
    fn same_task_link_in_different_courses_has_distinct_keys() {
        let (mut course, row) = sample();
        let now = DateTime::UNIX_EPOCH;
        let first = task(ID, &course, &row, now).unwrap();
        course.url = "https://mooc1.chaoxing.com/course/43".into();
        course.key = key(ID, "course", &course.url);
        let second = task(ID, &course, &row, now).unwrap();
        assert_ne!(first.source_key, second.source_key);
        assert_ne!(first.recording_course_key, second.recording_course_key);
    }

    #[test]
    fn unknown_status_and_unknown_deadline_are_independent() {
        let (mut course, mut row) = sample();
        let now = DateTime::UNIX_EPOCH;
        row.state = "待确认".into();
        let unknown = task(ID, &course, &row, now).unwrap();
        assert!(unknown.needs_verification());
        assert_eq!(unknown.state, State::NeedsReview);
        assert_eq!(unknown.platform_observed_state, None);
        assert_eq!(unknown.platform_state_observed_at_utc, None);
        assert_eq!(unknown.metadata["PlatformStatusText"], row.state);
        assert!(unknown.trusted_deadline().is_some());

        course.name = "更名课程".into();
        row.title = "更名任务".into();
        row.state = "已打回".into();
        row.deadline = "时间待定".into();
        let returned = task(ID, &course, &row, now).unwrap();
        assert_eq!(returned.source_key, unknown.source_key);
        assert_eq!(returned.state, State::Returned);
        assert_eq!(returned.deadline_evidence, Evidence::Unknown);
        assert!(returned.needs_verification());
        assert!(returned.trusted_deadline().is_none());
    }

    #[test]
    fn no_deadline_is_explicit_but_an_unreadable_start_needs_review() {
        let (course, mut row) = sample();
        let now = DateTime::UNIX_EPOCH;
        row.begin.clear();
        row.deadline = "无截止时间".into();
        let open = task(ID, &course, &row, now).unwrap();
        assert_eq!(open.deadline_kind, DeadlineKind::None);
        assert_eq!(open.deadline_evidence, Evidence::Unknown);
        assert!(!open.needs_verification());

        row.begin = "开放时间待定".into();
        let uncertain = task(ID, &course, &row, now).unwrap();
        assert!(uncertain.needs_verification());
        assert_eq!(uncertain.state, State::Completed);
        assert!(uncertain.begin_utc.is_none());
    }

    #[test]
    fn rejects_foreign_links_and_links_in_list_text() {
        let (course, mut row) = sample();
        let now = DateTime::UNIX_EPOCH;
        row.state.clone_from(&row.url);
        assert_eq!(task(ID, &course, &row, now).err(), Some("任务文本包含链接"));
        row.state = "未交".into();
        row.url = "https://example.invalid/task".into();
        assert_eq!(
            task(ID, &course, &row, now).err(),
            Some("任务链接无效或超出平台范围")
        );
    }
}
