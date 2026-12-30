use chrono::{DateTime, Utc};
use std::collections::BTreeMap;
use study_task_domain::{DeadlineKind, Draft, Evidence, Source, State, Task};
use study_task_store::{
    Change, CourseBatch, LinkEdit, PORTALS, Repository, Selection, StoreError, SyncBatch,
    portal_source,
};
use tempfile::tempdir;

fn at(minute: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000 + minute * 60, 0).unwrap()
}

// Deliberately reuse the course key to check isolation between platforms.
fn course_key() -> String {
    "ab".repeat(32)
}

fn names(id: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(course_key(), format!("测试课程-{id}"))])
}

fn select(repo: &mut Repository, id: &str) -> Selection {
    let mut requested = repo.portal_selection(id).unwrap();
    requested.keys.insert(course_key());
    requested.automatic = true;
    let saved = repo
        .select_portal(id, &requested, &names(id), at(0))
        .unwrap();
    assert!(saved.revision > requested.revision);
    assert_eq!(saved.keys, requested.keys);
    assert!(saved.automatic);
    saved
}

fn incoming(id: &str, minute: i64) -> Task {
    let mut task = Task::manual(
        Draft {
            platform_id: id.into(),
            course_name: format!("测试课程-{id}"),
            title: format!("任务-{minute}"),
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some(at(minute + 60)),
            ..Default::default()
        },
        at(minute),
    )
    .unwrap();
    task.source = portal_source(id).unwrap();
    let index = PORTALS.iter().position(|&p| p == id).unwrap() + 1;
    task.source_key = Some(format!("{index:064x}"));
    task.recording_course_key = course_key();
    task.deadline_evidence = Evidence::PlatformDate;
    task.observe(Some(State::Pending), "explicit", at(minute));
    task
}

fn batch(id: &str, minute: i64) -> SyncBatch {
    let task = incoming(id, minute);
    SyncBatch {
        courses: vec![CourseBatch {
            key: course_key(),
            name: task.course_name.clone(),
            rows: vec![(task, b"test-link".to_vec())],
            observed: 1,
            ..Default::default()
        }],
        requests: 2,
        ..Default::default()
    }
}

fn record(repo: &mut Repository, id: &str, sel: &Selection, minute: i64) -> Task {
    let input = batch(id, minute);
    let count = repo
        .record_portal(id, sel, &input, at(minute - 1), at(minute))
        .unwrap();
    assert_eq!(count, 1);
    repo.list()
        .unwrap()
        .into_iter()
        .find(|task| task.platform_id == id)
        .unwrap()
}

#[test]
fn seven_portals_share_one_list_and_merge_by_source_key_after_restart() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("portals.db");
    let mut repo = Repository::open(&path).unwrap();
    let mut saved = Vec::new();
    assert_eq!(PORTALS.len(), 7);
    for &id in PORTALS {
        let source = match id {
            "chaoxing" => Source::Chaoxing,
            "yuketang" | "changjiang" => Source::RainClassroom,
            "mooc" => Source::Mooc,
            "xuetang" => Source::Xuetang,
            "zhihuishu" => Source::Zhihuishu,
            "ucampus" => Source::Ucampus,
            _ => panic!("未知平台"),
        };
        let sel = select(&mut repo, id);
        let task = record(&mut repo, id, &sel, 2);
        assert_eq!(task.source, source);
        assert_eq!(task.course_key(), format!("{id}:{}", course_key()));
        saved.push((id, sel, task));
    }
    drop(repo);

    let mut repo = Repository::open(&path).unwrap();
    assert_eq!(repo.list().unwrap().len(), 7);
    for (id, sel, task) in saved {
        assert!(repo.portal_selection(id).unwrap() == sel);
        assert_eq!(repo.portal_names(id).unwrap(), names(id));
        let summary = repo.portal_summary(id).unwrap().unwrap();
        assert!(summary.contains("同步完成"));
        assert!(repo.visible_task(&task.id).unwrap().as_ref() == Some(&task));
        assert_eq!(repo.link(&task).unwrap(), Some(b"test-link".to_vec()));

        let updated = record(&mut repo, id, &sel, 4);
        assert_eq!(updated.id, task.id);
        assert!(updated.revision > task.revision);
        assert_eq!(updated.title, "任务-4");
        assert_eq!(updated.trusted_deadline(), Some(at(64)));
    }
    assert_eq!(repo.list().unwrap().len(), 7);
}

#[test]
fn manual_fields_and_link_survive_a_new_platform_observation() {
    let mut repo = Repository::open(":memory:").unwrap();
    let id = "mooc";
    let sel = select(&mut repo, id);
    let task = record(&mut repo, id, &sel, 2);
    let edit = Draft {
        title: "本地标题".into(),
        deadline_utc: Some(at(120)),
        ..Draft::from(&task)
    };
    let edited = repo
        .change_with_link(
            &task.id,
            task.revision,
            Change::Edit(edit),
            LinkEdit::Replace(b"local-link".to_vec()),
            at(3),
        )
        .unwrap();
    repo.change(
        &edited.id,
        edited.revision,
        Change::SetState(State::Ignored),
        at(4),
    )
    .unwrap();

    let updated = record(&mut repo, id, &sel, 6);
    assert_eq!(updated.id, task.id);
    assert_eq!(updated.title, "本地标题");
    assert_eq!(updated.trusted_deadline(), Some(at(120)));
    assert_eq!(updated.state, State::Ignored);
    assert_eq!(updated.platform_state_observed_at_utc, Some(at(6)));
    assert_eq!(repo.link(&updated).unwrap(), Some(b"local-link".to_vec()));
}

#[test]
fn a_foreign_row_rolls_back_the_whole_batch_even_for_shared_sources() {
    let mut repo = Repository::open(":memory:").unwrap();
    let id = "yuketang";
    let sel = select(&mut repo, id);
    let before = repo.portal_summary(id).unwrap();
    let mut input = batch(id, 2);
    let course = &mut input.courses[0];
    let mut foreign = incoming("changjiang", 2);
    foreign.course_name.clone_from(&course.name);
    course.rows.push((foreign, b"other-link".to_vec()));
    course.observed = 2;
    assert!(matches!(
        repo.record_portal(id, &sel, &input, at(1), at(2)),
        Err(StoreError::InvalidData)
    ));
    assert!(repo.list().unwrap().is_empty());
    assert_eq!(repo.portal_summary(id).unwrap(), before);

    let mut wrong_source = batch(id, 4);
    wrong_source.courses[0].rows[0].0.source = Source::Mooc;
    assert!(matches!(
        repo.record_portal(id, &sel, &wrong_source, at(3), at(4)),
        Err(StoreError::InvalidData)
    ));
    assert!(repo.list().unwrap().is_empty());
}

#[test]
fn a_source_key_collision_cannot_move_a_task_between_rain_portals() {
    let mut repo = Repository::open(":memory:").unwrap();
    let first = select(&mut repo, "yuketang");
    let second = select(&mut repo, "changjiang");
    let original = record(&mut repo, "yuketang", &first, 2);
    let mut input = batch("changjiang", 4);
    let (other, _) = &mut input.courses[0].rows[0];
    other.source_key.clone_from(&original.source_key);
    assert!(matches!(
        repo.record_portal("changjiang", &second, &input, at(3), at(4)),
        Err(StoreError::Conflict)
    ));
    assert!(repo.list().unwrap() == [original]);
    assert!(repo.portal_summary("changjiang").unwrap().is_none());
}

#[test]
fn stale_settings_and_in_flight_results_cannot_overwrite_a_new_revision() {
    let mut repo = Repository::open(":memory:").unwrap();
    let id = "xuetang";
    let old = select(&mut repo, id);
    let mut changed = old.clone();
    changed.automatic = false;
    let mut current = repo.select_portal(id, &changed, &names(id), at(2)).unwrap();
    assert!(!current.automatic);
    current.automatic = true;
    let current = repo.select_portal(id, &current, &names(id), at(3)).unwrap();
    assert!(current.automatic);
    assert_eq!(current.keys, old.keys);
    assert!(current.revision > old.revision);
    assert!(matches!(
        repo.select_portal(id, &old, &names(id), at(4)),
        Err(StoreError::Conflict)
    ));
    assert!(matches!(
        repo.record_portal(id, &old, &batch(id, 5), at(1), at(5)),
        Err(StoreError::Conflict)
    ));
    assert!(repo.portal_selection(id).unwrap() == current);
    assert!(repo.list().unwrap().is_empty());
}

#[test]
fn unread_catalog_or_course_preserves_the_last_successful_task() {
    let mut repo = Repository::open(":memory:").unwrap();
    let id = "ucampus";
    let sel = select(&mut repo, id);
    let task = record(&mut repo, id, &sel, 2);
    let catalog_failed = SyncBatch {
        requests: 1,
        issue: Some("目录读取失败"),
        ..Default::default()
    };
    let course_failed = SyncBatch {
        requests: 2,
        courses: vec![CourseBatch {
            key: course_key(),
            issue: Some("课程读取失败"),
            ..Default::default()
        }],
        ..Default::default()
    };
    for (minute, failure) in [(4, catalog_failed), (6, course_failed)] {
        let count = repo
            .record_portal(id, &sel, &failure, at(minute - 1), at(minute))
            .unwrap();
        assert_eq!(count, 0);
        let summary = repo.portal_summary(id).unwrap().unwrap();
        assert!(summary.contains("同步失败"));
        let tasks = repo.list().unwrap();
        assert_eq!(tasks.len(), 1);
        assert!(tasks[0] == task);
        assert_eq!(repo.link(&task).unwrap(), Some(b"test-link".to_vec()));
        assert_eq!(repo.portal_names(id).unwrap(), names(id));
        assert!(repo.portal_selection(id).unwrap() == sel);
    }
}
