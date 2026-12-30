use chrono::{DateTime, TimeDelta, Utc};
use study_task_domain::{Draft, Filter, Sort, State, StatusFilter, Task, TimeFilter};

fn now() -> DateTime<Utc> {
    "2028-02-29T09:00:00Z".parse().unwrap()
}

fn task() -> Task {
    Task::manual(
        Draft {
            title: "C++ Lab.03 期末测验".into(),
            platform_id: "mooc".into(),
            course_name: "算法设计".into(),
            notes: "复习 ÉTÉ 章节".into(),
            score_text: "A+ (96 / 100)".into(),
            ..Default::default()
        },
        now(),
    )
    .unwrap()
}

fn count(tasks: &[Task], search: &str) -> usize {
    Filter {
        search: search.into(),
        ..Default::default()
    }
    .apply(tasks, now(), &Utc)
    .len()
}

#[test]
fn empty_and_literal_substrings_keep_the_original_search_behavior() {
    let tasks = [task()];
    for search in [
        "",
        " \t\u{3000}\n",
        "  c++ LAB.03 期末 ",
        "末测",
        "大学 moOc",
        "法设",
        "été",
        "a+ (96 / 100)",
    ] {
        assert_eq!(count(&tasks, search), 1);
    }
    for search in ["Lab*03", "期末算法", "测验算法", "96/100", "不存在"] {
        assert_eq!(count(&tasks, search), 0);
    }
}

#[test]
fn every_word_must_match_the_same_task_in_any_field_or_order() {
    let mut tasks = [task(), task()];
    tasks[1].notes = "预习".into();
    tasks[1].score_text = "合格".into();
    assert_eq!(count(&tasks, " 96\t复习  设计\u{3000}中国大学\nLaB "), 1);
    assert_eq!(count(&tasks, "期末 c++ 期末"), 2);
    assert_eq!(count(&tasks, "合格 mooc 预习"), 1);
    assert_eq!(count(&tasks, "预习 96"), 0);
    assert_eq!(count(&tasks, "期末 设计 复习 缺词"), 0);
    assert_eq!(count(&[], "期末"), 0);
}

#[test]
fn private_fields_cannot_supply_even_one_missing_word() {
    let mut t = task();
    t.platform_id = "chaoxing".into();
    t.id = "internal-id".into();
    t.source_key = Some("source-only".into());
    t.recording_course_key = "recording-only".into();
    t.platform_state_evidence = "evidence-only".into();
    t.platform_attention_token = "attention-only".into();
    t.platform_attention_acknowledged_token = "ack-only".into();
    t.metadata.insert("Link".into(), "link-only".into());
    t.metadata.insert(
        "Private".into(),
        serde_json::json!({"nested": "hidden-only"}),
    );
    let tasks = [t];
    assert_eq!(count(&tasks, "学习通 期末"), 1);
    for private in [
        "chaoxing",
        "internal-id",
        "source-only",
        "recording-only",
        "evidence-only",
        "attention-only",
        "ack-only",
        "link-only",
        "hidden-only",
        "Private",
    ] {
        assert_eq!(count(&tasks, private), 0);
        assert_eq!(count(&tasks, &format!("期末 {private}")), 0);
    }
}

#[test]
fn multiword_search_preserves_other_filters_and_sort_order() {
    let mut tasks = [task(), task(), task(), task()];
    tasks[1].updated_at_utc = now() + TimeDelta::hours(1);
    tasks[2].state = State::Completed;
    tasks[3].course_name = "其他课程".into();
    let filter = Filter {
        status: StatusFilter::Active,
        time: TimeFilter::Unknown,
        sort: Sort::Updated,
        platform: "mooc".into(),
        course_key: tasks[0].course_key(),
        search: "复习 期末".into(),
    };
    let mut other = filter.clone();
    assert!(filter == other);
    let found = filter.apply(&tasks, now(), &Utc);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].id, tasks[1].id);
    assert_eq!(found[1].id, tasks[0].id);
    other.time = TimeFilter::Today;
    assert!(filter != other);
    assert!(other.apply(&tasks, now(), &Utc).is_empty());
    other.time = TimeFilter::All;
    other.platform = "pta".into();
    assert!(other.apply(&tasks, now(), &Utc).is_empty());
}
