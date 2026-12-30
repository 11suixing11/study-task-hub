use chrono::{DateTime, TimeDelta, Utc};
use study_task_domain::*;

fn now() -> DateTime<Utc> {
    "2027-01-06T09:00:00Z".parse().unwrap()
}

fn draft() -> Draft {
    Draft {
        title: "图的遍历".into(),
        platform_id: "pta".into(),
        ..Default::default()
    }
}

fn pta() -> Task {
    let mut t = Task::manual(
        Draft {
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some(now() + TimeDelta::hours(6)),
            ..draft()
        },
        now(),
    )
    .unwrap();
    t.source = Source::Pta;
    t.deadline_evidence = Evidence::PlatformDate;
    t
}

#[test]
fn manual_p1_applies_to_unfilled_and_no_deadline_tasks() {
    let mut t = Task::manual(draft(), now()).unwrap();
    assert_eq!(t.priority(now()), 4);
    t.edit(Draft {
        priority_override: Some(1),
        ..Draft::from(&t)
    })
    .unwrap();
    assert_eq!(t.priority(now()), 1);
    assert!(t.plans(now()).is_empty());

    t.edit(Draft {
        deadline_kind: DeadlineKind::None,
        priority_override: None,
        ..Draft::from(&t)
    })
    .unwrap();
    assert_eq!(t.priority(now()), 3);
    t.source = Source::Pta;
    t.edit(Draft {
        priority_override: Some(1),
        ..Draft::from(&t)
    })
    .unwrap();
    assert_eq!(t.overrides, overrides::PRIORITY);
    assert_eq!(t.priority(now()), 1);
    assert!(t.active());
    assert!(TimeFilter::NoDeadline.matches(&t, now(), &Utc));
    assert!(t.plans(now()).is_empty());
}

#[test]
fn elapsed_deadline_still_outranks_manual_priority() {
    let mut t = pta();
    assert_eq!(t.priority(now()), 2);
    t.priority_override = Some(4);
    let due = t.deadline_utc.unwrap();
    assert_eq!(t.priority(due - TimeDelta::seconds(1)), 4);
    assert_eq!(t.priority(due), 0);
    assert_eq!(t.priority(due + TimeDelta::seconds(1)), 0);
    t.deadline_evidence = Evidence::InferredYear;
    assert_eq!(t.priority(due), 0);
    t.deadline_evidence = Evidence::Unknown;
    t.priority_override = Some(1);
    assert_eq!(t.priority(due), 1);
}

#[test]
fn history_requires_boolean_true_on_a_collected_pta_task() {
    let mut t = pta();
    assert!(!t.missing_from_platform());
    for value in [
        false.into(),
        "true".into(),
        1.into(),
        serde_json::Value::Null,
    ] {
        t.metadata.insert("PtaMissing".into(), value);
        assert!(!t.missing_from_platform());
        assert!(t.active());
        assert_eq!(t.plans(now()).len(), 2);
    }
    t.metadata.insert("PtaMissing".into(), true.into());
    assert!(t.missing_from_platform());
    for source in [Source::Manual, Source::Mooc] {
        t.source = source;
        assert!(!t.missing_from_platform());
        assert!(t.active());
        assert_eq!(t.priority(now()), 2);
        assert_eq!(t.plans(now()).len(), 2);
    }
}

#[test]
fn history_pauses_reminders_and_resumes_with_original_evidence() {
    let mut t = pta();
    t.edit(Draft {
        priority_override: Some(1),
        progress_percent: Some(42.5),
        score_text: "17 / 20".into(),
        ..Draft::from(&t)
    })
    .unwrap();
    let original = t.clone();
    let plans = t.plans(now());
    assert_eq!(plans.len(), 2);
    t.metadata.insert("PtaMissing".into(), true.into());
    assert!(!t.active());
    assert!(t.plans(now()).is_empty());
    assert_eq!(t.priority(now()), 4);
    assert_eq!(t.priority(now() + TimeDelta::days(1)), 4);
    assert_eq!(t.trusted_deadline(), original.deadline_utc);

    t.metadata.remove("PtaMissing");
    assert!(t == original);
    assert!(t.active());
    assert_eq!(t.priority(now()), 1);
    assert_eq!(t.priority(now() + TimeDelta::days(1)), 0);
    let resumed = t.plans(now());
    assert_eq!(resumed.len(), 2);
    assert_eq!(resumed[0].id, plans[0].id);
    assert_eq!(resumed[1].id, plans[1].id);
    assert!(TimeFilter::Next24Hours.matches(&t, now(), &Utc));
}

#[test]
fn history_does_not_acknowledge_a_platform_change() {
    let mut t = pta();
    t.set_state(State::Completed).unwrap();
    t.observe(Some(State::Returned), "explicit", now());
    t.metadata.insert("NeedsVerification".into(), true.into());
    assert!(t.attention());
    let plans = t.plans(now());
    assert_eq!(plans.last().unwrap().kind, Kind::PlatformChanged);
    t.metadata.insert("PtaMissing".into(), true.into());
    assert!(!t.active());
    assert!(!t.attention());
    assert!(!t.needs_verification());
    assert!(t.plans(now()).is_empty());

    t.metadata.insert("PtaMissing".into(), false.into());
    assert!(t.active());
    assert!(t.attention());
    assert!(t.needs_verification());
    assert_eq!(t.state, State::Completed);
    assert_eq!(t.plans(now()).last().unwrap().id, plans.last().unwrap().id);
}

#[test]
fn history_is_searchable_but_excluded_from_date_counts_and_urgent_sorting() {
    let mut history = pta();
    history.metadata.insert("PtaMissing".into(), true.into());
    let day = Some(now().date_naive());
    for time in [
        TimeFilter::Today,
        TimeFilter::Next24Hours,
        TimeFilter::Next7Days,
        TimeFilter::Next30Days,
        TimeFilter::Custom(day, day),
    ] {
        assert!(!time.matches(&history, now(), &Utc));
    }
    history.deadline_utc = Some(now() - TimeDelta::hours(1));
    assert!(!TimeFilter::Overdue.matches(&history, now(), &Utc));
    let mut closed = Task::manual(draft(), now()).unwrap();
    closed.set_state(State::Completed).unwrap();
    let mut tasks = [history, closed, pta()];
    let mut filter = Filter {
        platform: "pta".into(),
        search: "遍历".into(),
        ..Default::default()
    };
    for sort in [Sort::Priority, Sort::Deadline] {
        filter.sort = sort;
        let list = filter.apply(&tasks, now(), &Utc);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].id, tasks[2].id);
        assert_eq!(list[1].id, tasks[1].id);
        assert_eq!(list[2].id, tasks[0].id);
    }
    filter.status = StatusFilter::Active;
    let active = filter.apply(&tasks, now(), &Utc);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, tasks[2].id);

    tasks[0].deadline_utc = None;
    tasks[0].deadline_kind = DeadlineKind::None;
    assert!(!TimeFilter::NoDeadline.matches(&tasks[0], now(), &Utc));
    tasks[0].deadline_kind = DeadlineKind::Unknown;
    assert!(!TimeFilter::Unknown.matches(&tasks[0], now(), &Utc));
}
