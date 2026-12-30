use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use study_task_domain::*;
fn now() -> DateTime<Utc> {
    "2026-12-31T15:30:00Z".parse().unwrap()
}
fn manual() -> Task {
    let mut t = Task::manual(
        Draft {
            title: " Task ".into(),
            platform_id: "pta".into(),
            course_name: "英语+练习".into(),
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some("2027-01-01T00:00:00Z".parse().unwrap()),
            ..Default::default()
        },
        now(),
    )
    .unwrap();
    t.id = "test".into();
    t
}
#[test]
fn legacy_ids_match_dotnet_vectors() {
    let t = manual();
    assert_eq!(
        t.course_key(),
        "pta:BA5387F4C1F6D06D5A55F7378141524ED6619D3BACAC47346253D7926C96708F"
    );
    assert_eq!(
        Plan::new_task(&t, now()).id,
        "1BF60C54BCABAEA38B463CECFBF6CE656F3E0460014810F617F8EEF652E2C326"
    );
    let plans = t.plans(now());
    assert_eq!(
        plans[0].id,
        "F2FD5A88CA8EF7A5992940904B194A0297EE1C68704001029498EF5B2762DD36"
    );
    assert_eq!(plans[0].due_ms, 1798761600000 - 86400000);
    assert_eq!(plans[1].due_ms, 1798761600000 + 7200000);
    assert_eq!(t.plans(t.deadline_utc.unwrap()).len(), 2);
    assert_eq!(
        t.plans(t.deadline_utc.unwrap() + TimeDelta::seconds(1))
            .len(),
        1
    );
}
#[test]
fn evidence_controls_plans_and_manual_confirmation() {
    for e in [
        Evidence::Unknown,
        Evidence::RemainingTime,
        Evidence::InferredYear,
        Evidence::PlatformDate,
    ] {
        let mut t = manual();
        t.source = Source::Pta;
        t.deadline_evidence = e;
        assert_eq!(
            t.priority(now()),
            if e == Evidence::Unknown { 4 } else { 2 }
        );
        assert_eq!(
            t.plans(now()).len(),
            if e == Evidence::PlatformDate { 2 } else { 0 }
        );
        t.edit(Draft {
            confirm_deadline: true,
            ..Draft::from(&t)
        })
        .unwrap();
        assert_eq!(t.overrides, overrides::DEADLINE);
        assert_eq!(t.plans(now()).len(), 2);
    }
}
#[test]
fn manual_completion_survives_reopening_and_ack_is_stable() {
    let mut t = manual();
    t.source = Source::Pta;
    t.observe(Some(State::Completed), "explicit", now());
    t.set_state(State::Completed).unwrap();
    t.observe(Some(State::Pending), "weak", now());
    assert!(!t.attention());
    t.observe(Some(State::Returned), "explicit", now());
    assert!(t.active());
    assert_eq!(t.state, State::Completed);
    let token = t.platform_attention_token.clone();
    let plan = t.plans(now());
    assert_eq!(plan[0].kind, Kind::PlatformChanged);
    for state in [None, Some(State::NeedsReview), Some(State::Pending)] {
        t.observe(state, "explicit", now());
        assert!(t.attention());
        assert_eq!(t.platform_attention_token, token);
    }
    t.acknowledge();
    t.observe(Some(State::Returned), "explicit", now());
    assert!(!t.active());
    assert!(t.plans(now()).is_empty());
    t.observe(Some(State::Completed), "explicit", now());
    t.observe(Some(State::Pending), "explicit", now());
    assert!(t.attention());
    assert_ne!(token, t.platform_attention_token);
}
#[test]
fn validation_and_edits_do_not_confuse_score_with_progress() {
    let mut t = manual();
    t.source = Source::Mooc;
    t.overrides = overrides::LINK;
    assert_eq!(t.set_state(State::Returned), Err(RuleError::Return));
    let mut d = Draft::from(&t);
    d.title = "new".into();
    d.progress_percent = Some(90.0);
    d.score_text = "100".into();
    d.priority_override = Some(1);
    t.edit(d).unwrap();
    assert_eq!(
        t.overrides,
        overrides::TITLE
            | overrides::LINK
            | overrides::PROGRESS
            | overrides::PRIORITY
            | overrides::SCORE
    );
    assert_eq!(t.set_state(State::Completed), Err(RuleError::Progress));
    assert_eq!(
        t.edit(Draft {
            platform_id: "mooc".into(),
            ..Draft::from(&t)
        }),
        Err(RuleError::PlatformChanged)
    );
    assert_eq!(
        t.edit(Draft {
            begin_utc: Some(now() + TimeDelta::days(1)),
            ..Draft::from(&t)
        }),
        Err(RuleError::InvalidTime)
    );
    assert_eq!(t.title, "new");
}
#[test]
fn local_calendar_and_duration_filters_are_distinct() {
    let mut tasks = [manual(), manual(), manual(), manual(), manual()];
    tasks[0].deadline_utc = Some(now() - TimeDelta::hours(1));
    tasks[1].deadline_utc = Some(now() + TimeDelta::hours(24));
    tasks[2].deadline_utc = Some(now() + TimeDelta::hours(145));
    tasks[3].deadline_kind = DeadlineKind::None;
    tasks[3].deadline_utc = None;
    tasks[4].deadline_kind = DeadlineKind::Unknown;
    tasks[4].deadline_utc = None;
    let zone = FixedOffset::east_opt(8 * 3600).unwrap();
    use TimeFilter::*;
    for (time, n) in [
        (Today, 1),
        (Overdue, 1),
        (Next24Hours, 1),
        (Next7Days, 1),
        (Next30Days, 2),
        (NoDeadline, 1),
        (Unknown, 1),
        (Custom(Some("2027-01-01".parse().unwrap()), Option::None), 2),
        (Custom(Option::None, Option::None), 0),
    ] {
        assert_eq!(
            Filter {
                time,
                ..Default::default()
            }
            .apply(&tasks, now(), &zone)
            .len(),
            n
        );
    }
}
#[test]
fn combined_search_and_priority_order() {
    let mut tasks = [manual(), manual(), manual()];
    tasks[0].id = "a".into();
    tasks[0].state = State::Completed;
    tasks[1].id = "c".into();
    tasks[1].deadline_utc = Some(now() + TimeDelta::hours(1));
    tasks[2].id = "b".into();
    tasks[2].deadline_utc = Some(now());
    let filter = Filter {
        search: " tAsk ".into(),
        platform: "pta".into(),
        course_key: tasks[0].course_key(),
        ..Default::default()
    };
    assert_eq!(
        filter
            .apply(&tasks, now(), &Utc)
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        ["b", "c", "a"]
    );
    let filter = Filter {
        status: StatusFilter::Active,
        search: "英语".into(),
        ..filter
    };
    assert_eq!(filter.apply(&tasks, now(), &Utc).len(), 2);
}
