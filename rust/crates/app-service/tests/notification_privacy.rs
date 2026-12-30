use chrono::{DateTime, TimeDelta, Utc};
use study_task_app::deliver;
use study_task_domain::{DeadlineKind, Draft};
use study_task_store::Repository;

fn add_task(repo: &mut Repository, title: &str, now: DateTime<Utc>) {
    repo.create(
        Draft {
            title: title.into(),
            platform_id: "pta".into(),
            course_name: "合成课程".into(),
            notes: "合成备注".into(),
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some(now + TimeDelta::hours(1)),
            ..Default::default()
        },
        now,
    )
    .unwrap();
}

fn check_delivery(repo: &mut Repository, now: DateTime<Utc>, expected: &str, accept: bool) {
    let result = deliver(repo, now, |caption, body| {
        assert_eq!(caption, "学习任务中心");
        assert_eq!(body, expected);
        accept
    })
    .unwrap();
    assert_eq!(result, Some(accept));
}

fn check_silent(repo: &mut Repository, now: DateTime<Utc>) {
    let result = deliver(repo, now, |_, _| panic!("不应投递提醒")).unwrap();
    assert_eq!(result, None);
}

#[test]
fn each_retry_uses_current_privacy_and_keeps_the_original_backoff() {
    let mut repo = Repository::open(":memory:").unwrap();
    let now = Utc::now();
    repo.set_notifications(true).unwrap();
    add_task(&mut repo, "合成任务", now);
    let visible = "24 小时内截止 · 合成任务";
    check_delivery(&mut repo, now, visible, false);

    repo.set_notification_preferences(None, true).unwrap();
    check_silent(&mut repo, now + TimeDelta::seconds(59));
    let hidden = "24 小时内截止，请打开学习清单查看。";
    check_delivery(&mut repo, now + TimeDelta::minutes(1), hidden, false);

    repo.set_notification_preferences(None, false).unwrap();
    check_silent(&mut repo, now + TimeDelta::seconds(359));
    check_delivery(&mut repo, now + TimeDelta::minutes(6), visible, true);
    check_silent(&mut repo, now + TimeDelta::minutes(7));

    repo.set_notification_preferences(None, true).unwrap();
    let overdue = now + TimeDelta::hours(3);
    let overdue_message = "任务已逾期，请打开学习清单查看。";
    check_delivery(&mut repo, overdue, overdue_message, true);
    check_silent(&mut repo, overdue);
}

#[test]
fn merged_delivery_only_reports_the_count_in_both_modes() {
    let now = Utc::now();
    let summary = "共 2 条提醒，请打开学习清单查看。";
    for hide in [true, false] {
        let mut repo = Repository::open(":memory:").unwrap();
        repo.set_notifications(true).unwrap();
        repo.set_notification_preferences(None, hide).unwrap();
        add_task(&mut repo, "合成甲", now);
        add_task(&mut repo, "合成乙", now);
        check_delivery(&mut repo, now, summary, true);
        check_silent(&mut repo, now + TimeDelta::minutes(3));
    }
}
