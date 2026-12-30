use chrono::{DateTime, TimeDelta, Utc};
use serde_json::json;
use study_task_app::{Address, Protect, save, save_resolved};
use study_task_domain::{DeadlineKind, Draft, Evidence, Source, State, Task, overrides};
use study_task_store::{Change, CourseBatch, Repository, Selection, StoreError, SyncBatch};

struct Vault;

impl Protect for Vault {
    fn seal(&self, _: &str) -> Result<Vec<u8>, StoreError> {
        Ok(vec![9])
    }

    fn open(&self, _: &[u8]) -> Result<String, StoreError> {
        Err(StoreError::Protection)
    }
}

fn now() -> DateTime<Utc> {
    "2026-12-01T00:00:00Z".parse().unwrap()
}

fn only_task(repo: &Repository) -> Task {
    let mut tasks = repo.list().unwrap();
    assert_eq!(tasks.len(), 1);
    tasks.pop().unwrap()
}

fn sync(repo: &mut Repository, row: &Task, link: u8) -> Task {
    let selection = repo.selection().unwrap();
    let batch = SyncBatch {
        courses: vec![CourseBatch {
            key: row.course_key(),
            name: row.course_name.clone(),
            rows: vec![(row.clone(), vec![link])],
            observed: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(
        repo.record_pta(&selection, &batch, now(), now()).unwrap(),
        1
    );
    only_task(repo)
}

fn pta_repository(row: &Task) -> Repository {
    let mut repo = Repository::open(":memory:").unwrap();
    repo.select_pta(
        &Selection {
            keys: [row.course_key()].into(),
            ..Default::default()
        },
        now(),
    )
    .unwrap();
    repo
}

fn fixture() -> (Repository, Task) {
    let mut row = Task::manual(
        Draft {
            platform_id: "pta".into(),
            title: "练习".into(),
            course_name: "数据结构".into(),
            begin_utc: Some(now()),
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some(now() + TimeDelta::days(2)),
            ..Default::default()
        },
        now(),
    )
    .unwrap();
    row.source = Source::Pta;
    row.source_key = Some(format!("pta:{}", "A".repeat(64)));
    row.recording_course_key = format!("pta:{}", "B".repeat(64));
    row.deadline_evidence = Evidence::PlatformDate;
    row.metadata
        .insert("NeedsVerification".into(), json!(false));
    row.observe(Some(State::Pending), "explicit", now());
    let mut repo = pta_repository(&row);
    let original = sync(&mut repo, &row, 1);
    (repo, original)
}

#[test]
fn identical_sync_does_not_block_saving_notes() {
    let (mut repo, old) = fixture();
    let mut draft = Draft::from(&old);
    draft.notes = "保留备注".into();
    let latest = sync(&mut repo, &old, 1);
    assert!(latest.revision > old.revision);
    assert!(matches!(
        repo.change(&old.id, old.revision, Change::Edit(draft.clone()), now()),
        Err(StoreError::Conflict)
    ));

    let saved = save(&mut repo, &Vault, Some(&old), draft, Address::Keep, now()).unwrap();
    assert_eq!(saved.revision, latest.revision + 1);
    assert_eq!(saved.notes, "保留备注");
    assert_eq!(saved.overrides, 0);
    assert!(only_task(&repo) == saved);
}

#[test]
fn notes_keep_synced_times_state_and_unreadable_link() {
    let (mut repo, old) = fixture();
    let mut draft = Draft::from(&old);
    draft.notes = "本地备注".into();
    draft.title = format!(" {} ", old.title);
    let mut row = old.clone();
    row.title = "新标题".into();
    row.begin_utc = Some(now() + TimeDelta::days(3));
    row.deadline_utc = Some(now() + TimeDelta::days(4));
    row.deadline_evidence = Evidence::RemainingTime;
    row.observe(Some(State::Completed), "explicit", now());
    row.metadata
        .insert("PlatformStatusText".into(), json!("END"));
    row.metadata
        .insert("DisplayedTimeText".into(), json!("新时间"));
    let latest = sync(&mut repo, &row, 2);
    assert_eq!(latest.state, State::Completed);
    assert_eq!(latest.begin_utc, row.begin_utc);
    assert_eq!(latest.deadline_utc, row.deadline_utc);
    let saved = save(&mut repo, &Vault, Some(&old), draft, Address::Keep, now()).unwrap();

    assert_eq!(repo.link(&saved).unwrap(), Some(vec![2]));
    let expected = Task {
        revision: latest.revision + 1,
        notes: "本地备注".into(),
        ..latest
    };
    assert!(saved == expected);
    assert_eq!(saved.overrides & overrides::DEADLINE, 0);
    row.deadline_utc = Some(now() + TimeDelta::days(5));
    assert_eq!(sync(&mut repo, &row, 3).deadline_utc, row.deadline_utc);
}

#[test]
fn matching_synced_deadline_preserves_manual_override() {
    let (mut repo, old) = fixture();
    let mut draft = Draft::from(&old);
    let chosen = Some(now() + TimeDelta::days(4));
    draft.deadline_utc = chosen;
    assert!(!draft.confirm_deadline);

    let mut row = old.clone();
    row.deadline_utc = chosen;
    row.deadline_evidence = Evidence::RemainingTime;
    let latest = sync(&mut repo, &row, 2);
    assert_eq!(latest.deadline_utc, chosen);
    assert_eq!(latest.trusted_deadline(), None);

    let saved = save(&mut repo, &Vault, Some(&old), draft, Address::Keep, now()).unwrap();
    assert_eq!(saved.overrides, overrides::DEADLINE);
    assert_eq!(saved.trusted_deadline(), chosen);
    row.deadline_utc = Some(now() + TimeDelta::days(5));
    assert_eq!(sync(&mut repo, &row, 3).deadline_utc, chosen);
}

#[test]
fn resolving_title_conflict_preserves_subsequent_sync() {
    let (mut repo, old) = fixture();
    let mut draft = Draft::from(&old);
    draft.title = "我的标题".into();
    draft.notes = "本地备注".into();
    draft.priority_override = Some(2);
    let mut row = old.clone();
    row.title = "平台新标题".into();
    let latest = sync(&mut repo, &row, 2);
    assert!(matches!(
        save(
            &mut repo,
            &Vault,
            Some(&old),
            draft.clone(),
            Address::Keep,
            now()
        ),
        Err(StoreError::EditConflict)
    ));
    assert!(only_task(&repo) == latest);

    row.course_name = "课程更名".into();
    row.deadline_kind = DeadlineKind::None;
    row.deadline_utc = None;
    row.deadline_evidence = Evidence::Unknown;
    let current = sync(&mut repo, &row, 3);
    let saved = save_resolved(&mut repo, &Vault, Some(&old), draft, Address::Keep, now()).unwrap();
    assert_eq!(repo.link(&saved).unwrap(), Some(vec![3]));
    let expected = Task {
        revision: current.revision + 1,
        title: "我的标题".into(),
        notes: "本地备注".into(),
        priority_override: Some(2),
        overrides: overrides::TITLE | overrides::PRIORITY,
        ..current
    };
    assert!(saved == expected);
    assert_eq!(sync(&mut repo, &row, 4).title, "我的标题");
}

#[test]
fn confirming_the_old_deadline_requires_a_choice_when_it_moves() {
    let (mut repo, old) = fixture();
    let mut draft = Draft::from(&old);
    draft.confirm_deadline = true;
    let mut row = old.clone();
    row.begin_utc = Some(now() + TimeDelta::hours(1));
    row.deadline_kind = DeadlineKind::None;
    row.deadline_utc = None;
    row.deadline_evidence = Evidence::Unknown;
    sync(&mut repo, &row, 2);
    assert!(matches!(
        save(
            &mut repo,
            &Vault,
            Some(&old),
            draft.clone(),
            Address::Keep,
            now()
        ),
        Err(StoreError::EditConflict)
    ));
    let saved = save_resolved(&mut repo, &Vault, Some(&old), draft, Address::Keep, now()).unwrap();
    assert_eq!(saved.begin_utc, row.begin_utc);
    assert_eq!(saved.deadline_kind, DeadlineKind::Known);
    assert_eq!(saved.trusted_deadline(), old.deadline_utc);
    assert_eq!(saved.overrides, overrides::DEADLINE);
}

#[test]
fn matching_and_disjoint_edits_keep_existing_overrides() {
    let (mut repo, old) = fixture();
    let mut draft = Draft::from(&old);
    draft.score_text = " 通过 ".into();
    draft.begin_utc = Some(now() + TimeDelta::hours(2));
    let other = Draft {
        score_text: "通过".into(),
        progress_percent: Some(75.0),
        notes: "另一处的备注".into(),
        ..Draft::from(&old)
    };
    repo.change(&old.id, old.revision, Change::Edit(other), now())
        .unwrap();
    let saved = save(&mut repo, &Vault, Some(&old), draft, Address::Keep, now()).unwrap();
    assert_eq!(saved.score_text, "通过");
    assert_eq!(saved.progress_percent, Some(75.0));
    assert_eq!(saved.notes, "另一处的备注");
    assert_eq!(saved.begin_utc, Some(now() + TimeDelta::hours(2)));
    assert_eq!(
        saved.overrides,
        overrides::SCORE | overrides::PROGRESS | overrides::BEGIN
    );
}

#[test]
fn stale_link_replacement_and_removal_require_consent() {
    for (address, expected) in [
        (
            "https://pintia.cn/problem-sets/2/exam/overview",
            Some(vec![9]),
        ),
        ("", None),
    ] {
        let (mut repo, old) = fixture();
        let mut row = old.clone();
        row.title = "平台更新".into();
        let latest = sync(&mut repo, &row, 2);
        let draft = Draft::from(&old);
        assert!(matches!(
            save(
                &mut repo,
                &Vault,
                Some(&old),
                draft.clone(),
                Address::Set(address),
                now()
            ),
            Err(StoreError::EditConflict)
        ));
        assert_eq!(repo.link(&latest).unwrap(), Some(vec![2]));
        let saved = save_resolved(
            &mut repo,
            &Vault,
            Some(&old),
            draft,
            Address::Set(address),
            now(),
        )
        .unwrap();
        assert_eq!(saved.title, row.title);
        assert_eq!(saved.overrides, overrides::LINK);
        assert_eq!(repo.link(&saved).unwrap(), expected);
    }
}

#[test]
fn resolving_a_conflict_still_checks_the_link_platform() {
    let (mut repo, old) = fixture();
    let latest = sync(&mut repo, &old, 2);
    assert!(matches!(
        save_resolved(
            &mut repo,
            &Vault,
            Some(&old),
            Draft::from(&old),
            Address::Set("https://example.invalid/task"),
            now()
        ),
        Err(StoreError::UnsafeAddress)
    ));
    assert_eq!(repo.link(&latest).unwrap(), Some(vec![2]));
}

fn manual_fixture() -> (Repository, Task) {
    let mut repo = Repository::open(":memory:").unwrap();
    let task = repo
        .create(
            Draft {
                title: "手动任务".into(),
                platform_id: "pta".into(),
                ..Default::default()
            },
            now(),
        )
        .unwrap();
    (repo, task)
}

#[test]
fn deleted_or_replaced_tasks_cannot_be_overwritten() {
    let (mut repo, old) = manual_fixture();
    let mut draft = Draft::from(&old);
    draft.notes = "旧任务备注".into();
    repo.delete(&old.id, old.revision).unwrap();
    assert!(matches!(
        save(
            &mut repo,
            &Vault,
            Some(&old),
            draft.clone(),
            Address::Keep,
            now()
        ),
        Err(StoreError::Conflict)
    ));
    assert!(matches!(
        save_resolved(
            &mut repo,
            &Vault,
            Some(&old),
            draft.clone(),
            Address::Keep,
            now()
        ),
        Err(StoreError::Conflict)
    ));
    assert!(repo.list().unwrap().is_empty());

    let mut row = old.clone();
    row.source = Source::Pta;
    row.source_key = Some(format!("pta:{}", "C".repeat(64)));
    row.recording_course_key = format!("pta:{}", "B".repeat(64));
    let mut other = pta_repository(&row);
    let replacement = sync(&mut other, &row, 2);
    assert_eq!(replacement.id, old.id);
    assert_eq!(replacement.revision, old.revision);
    assert_ne!(replacement.source, old.source);

    // 同为采集任务时，仅来源键变化也必须拒绝覆盖。
    let mut different_key = replacement.clone();
    different_key.source_key = Some(format!("pta:{}", "A".repeat(64)));
    for original in [&old, &different_key] {
        assert!(matches!(
            save_resolved(
                &mut other,
                &Vault,
                Some(original),
                draft.clone(),
                Address::Keep,
                now()
            ),
            Err(StoreError::Conflict)
        ));
        assert!(only_task(&other) == replacement);
        assert_eq!(other.link(&replacement).unwrap(), Some(vec![2]));
    }
}

#[test]
fn stale_edits_cannot_cross_platforms() {
    let (mut repo, old) = manual_fixture();
    let mut moved = Draft::from(&old);
    moved.platform_id = "mooc".into();
    let current = repo
        .change(
            &old.id,
            old.revision,
            Change::SetState(State::Ignored),
            now(),
        )
        .unwrap();
    assert!(matches!(
        save_resolved(
            &mut repo,
            &Vault,
            Some(&old),
            moved.clone(),
            Address::Keep,
            now()
        ),
        Err(StoreError::Conflict)
    ));
    let latest = save(
        &mut repo,
        &Vault,
        Some(&current),
        moved,
        Address::Keep,
        now(),
    )
    .unwrap();
    assert_eq!(latest.platform_id, "mooc");
    assert!(matches!(
        save_resolved(
            &mut repo,
            &Vault,
            Some(&old),
            Draft::from(&old),
            Address::Keep,
            now()
        ),
        Err(StoreError::Conflict)
    ));
    assert!(only_task(&repo) == latest);
}
