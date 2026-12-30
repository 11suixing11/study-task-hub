use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use study_task_app::{Protect, pta};
use study_task_domain::{DeadlineKind, Draft, Evidence, Kind, State, Task, TimeFilter, overrides};
use study_task_store::{Change, Repository, Selection, StoreError, open_development_database};

struct Vault;
impl Protect for Vault {
    fn seal(&self, _: &str) -> Result<Vec<u8>, StoreError> {
        Ok(vec![1])
    }

    fn open(&self, _: &[u8]) -> Result<String, StoreError> {
        unreachable!()
    }
}

fn at(hours: i64) -> DateTime<Utc> {
    "2027-01-01T00:00:00Z".parse::<DateTime<Utc>>().unwrap() + TimeDelta::hours(hours)
}

fn pending() -> Value {
    json!({
        "problemSet": {"id": 3, "name": "排序", "type": "EXERCISE",
            "timeType": "FIXED_TIME", "startAt": at(-2), "endAt": at(20)},
        "exam": {"id": 4, "userId": 1, "problemSetId": 3,
            "status": "PROCESSING", "ended": false, "endAt": at(6)}
    })
}

fn completed() -> Value {
    let mut detail = pending();
    detail["exam"]["status"] = json!("END");
    detail["exam"]["ended"] = json!(true);
    detail
}

fn read(selection: Option<&Selection>, detail: &Value) -> pta::Report {
    pta::run(
        |url| {
            Ok(if url.ends_with("/current") {
                json!({"user":{"id":1}})
            } else if url.contains("member-visible") {
                json!({"total":1,"userGroups":[{"id":2,"type":"STUDENT_USER","name":"算法"}]})
            } else if url.contains("filter=") {
                json!({"total":0,"problemSets":[]})
            } else if url.contains("user-groups/2?") {
                json!({"total":1,"problemSets":[{"id":3,"name":"排序"}]})
            } else {
                assert!(url.ends_with("/3/exams"));
                detail.clone()
            })
        },
        selection,
        &Vault,
    )
}

fn select(repo: &mut Repository) {
    let catalog = read(None, &Value::Null).catalog.unwrap();
    let selection = Selection {
        keys: catalog.into_keys().collect(),
        ..Default::default()
    };
    repo.select_pta(&selection, at(0)).unwrap();
}

fn fixture() -> Repository {
    let mut repo = Repository::open(":memory:").unwrap();
    select(&mut repo);
    repo
}

fn sync(repo: &mut Repository, detail: &Value) -> Task {
    let selection = repo.selection().unwrap();
    let batch = read(Some(&selection), detail).batch;
    assert_eq!(
        repo.record_pta(&selection, &batch, at(0), at(0)).unwrap(),
        1
    );
    let mut tasks = repo.list().unwrap();
    assert_eq!(tasks.len(), 1);
    tasks.pop().unwrap()
}

fn change(repo: &mut Repository, task: &Task, change: Change) -> Task {
    repo.change(&task.id, task.revision, change, at(0)).unwrap()
}

fn assert_uncertain_time(t: &Task) {
    assert!(t.needs_verification());
    assert_eq!(t.deadline_evidence, Evidence::Unknown);
    assert_eq!(t.trusted_deadline(), None);
    assert_eq!(t.usable_deadline(), None);
    assert!(TimeFilter::Unknown.matches(t, at(0), &Utc));
    assert!(!TimeFilter::Next24Hours.matches(t, at(0), &Utc));
    assert!(!TimeFilter::Overdue.matches(t, at(9), &Utc));
    assert!(t.plans(at(0)).iter().all(|p| p.deadline_ms.is_none()));
    t.clone().edit(Draft::from(t)).unwrap();
}

#[test]
fn missing_personal_end_cancels_deadline_claims_until_confirmed() {
    let mut repo = fixture();
    let first = sync(&mut repo, &pending());
    assert_eq!(first.trusted_deadline(), Some(at(6)));
    assert_eq!(repo.delivery_states().unwrap().len(), 2);
    repo.set_notifications(true).unwrap();
    let mut detail = pending();
    detail["exam"].as_object_mut().unwrap().remove("endAt");
    let stale = sync(&mut repo, &detail);
    assert_eq!(stale.state, State::Pending);
    assert_eq!(stale.deadline_utc, first.deadline_utc);
    assert_uncertain_time(&stale);
    assert!(
        stale.metadata["DisplayedTimeText"]
            .as_str()
            .unwrap()
            .ends_with("个人截止 - · 依据 待核对")
    );
    assert!(repo.delivery_states().unwrap().is_empty());
    assert!(repo.claim(at(0)).unwrap().is_empty());
    assert!(repo.claim(at(8)).unwrap().is_empty());

    let draft = Draft {
        confirm_deadline: true,
        ..Draft::from(&stale)
    };
    let fixed = change(&mut repo, &stale, Change::Edit(draft));
    assert_ne!(fixed.overrides & overrides::DEADLINE, 0);
    detail["problemSet"]["startAt"] = json!(at(8));
    let kept = sync(&mut repo, &detail);
    assert_eq!(kept.trusted_deadline(), Some(at(6)));
    assert_eq!(kept.begin_utc, first.begin_utc);
    assert_eq!(repo.claim(at(0)).unwrap()[0].kind, Kind::DueSoon);
}

#[test]
fn postponed_start_archives_old_end_and_accepts_a_new_one() {
    let mut repo = fixture();
    sync(&mut repo, &pending());
    let mut detail = pending();
    detail["problemSet"]["startAt"] = json!(at(8));
    for _ in 0..2 {
        let t = sync(&mut repo, &detail);
        assert_uncertain_time(&t);
        assert_eq!(t.begin_utc, Some(at(8)));
        assert_eq!(t.deadline_utc, None);
        assert_eq!(t.metadata["PtaPreviousDeadlineUtc"], json!(at(6)));
    }
    detail["exam"]["endAt"] = json!(at(12));
    let current = sync(&mut repo, &detail);
    assert!(!current.needs_verification());
    assert_eq!(current.trusted_deadline(), Some(at(12)));
    assert_eq!(current.deadline_evidence, Evidence::PlatformDate);
    repo.set_notifications(true).unwrap();
    let claims = repo.claim(at(0)).unwrap();
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].kind, Kind::DueSoon);

    detail["problemSet"]["timeType"] = json!("ALWAYS_AVAILABLE");
    let unlimited = sync(&mut repo, &detail);
    assert_eq!(unlimited.deadline_kind, DeadlineKind::None);
    assert_eq!(unlimited.deadline_utc, None);
    assert!(repo.claim(at(15)).unwrap().is_empty());
}

#[test]
fn status_and_time_recover_independently() {
    let mut repo = fixture();
    let first = sync(&mut repo, &completed());
    assert!(!first.active());
    let mut detail = pending();
    detail["exam"]["status"] = json!("END");
    let review = sync(&mut repo, &detail);
    assert_eq!(review.state, State::NeedsReview);
    assert!(review.active() && review.needs_verification());
    assert_eq!(
        review.metadata["PlatformStatusText"],
        "- · 答卷 END · ended false"
    );
    assert_eq!(review.trusted_deadline(), Some(at(6)));
    assert!(TimeFilter::Next24Hours.matches(&review, at(0), &Utc));
    repo.set_notifications(true).unwrap();
    assert_eq!(repo.claim(at(0)).unwrap()[0].kind, Kind::DueSoon);

    let mut no_time = completed();
    no_time["problemSet"]["endAt"] = Value::Null;
    let closed = sync(&mut repo, &no_time);
    assert_uncertain_time(&closed);
    assert_eq!(closed.state, State::Completed);
    assert!(!closed.active());
    let restored = sync(&mut repo, &completed());
    assert!(!restored.needs_verification());
    assert_eq!(restored.state, State::Completed);
    assert_eq!(restored.trusted_deadline(), Some(at(20)));
}

#[test]
fn manual_begin_blocks_an_incompatible_platform_deadline() {
    let mut repo = fixture();
    let t = sync(&mut repo, &pending());
    let draft = Draft {
        begin_utc: Some(at(4)),
        ..Draft::from(&t)
    };
    change(&mut repo, &t, Change::Edit(draft));
    let mut detail = pending();
    detail["exam"]["endAt"] = json!(at(3));
    let conflict = sync(&mut repo, &detail);
    assert_eq!(conflict.begin_utc, Some(at(4)));
    assert_uncertain_time(&conflict);
    assert!(
        conflict.metadata["DisplayedTimeText"]
            .as_str()
            .unwrap()
            .ends_with("依据 exam.endAt")
    );
    let restored = sync(&mut repo, &pending());
    assert_eq!(restored.begin_utc, Some(at(4)));
    assert_eq!(restored.trusted_deadline(), Some(at(6)));
    assert!(!restored.needs_verification());
}

#[test]
fn manual_interval_survives_unknown_and_explicit_updates_without_pinning_state() {
    let mut repo = fixture();
    let t = sync(&mut repo, &completed());
    let draft = Draft {
        begin_utc: Some(at(-1)),
        deadline_utc: Some(at(4)),
        ..Draft::from(&t)
    };
    let fixed = change(&mut repo, &t, Change::Edit(draft));
    assert_eq!(fixed.overrides, overrides::BEGIN | overrides::DEADLINE);
    let mut detail = pending();
    detail["problemSet"]["startAt"] = json!(at(8));
    detail["exam"]["status"] = json!("UNKNOWN");
    detail["exam"]["endAt"] = Value::Null;
    let review = sync(&mut repo, &detail);
    assert_eq!(review.state, State::NeedsReview);
    assert_eq!(review.begin_utc, fixed.begin_utc);
    assert_eq!(review.trusted_deadline(), fixed.deadline_utc);
    assert!(TimeFilter::Next24Hours.matches(&review, at(0), &Utc));

    detail["exam"]["status"] = json!("PROCESSING");
    detail["exam"]["endAt"] = json!(at(12));
    let current = sync(&mut repo, &detail);
    assert_eq!(current.state, State::Pending);
    assert!(!current.needs_verification());
    assert_eq!(current.begin_utc, fixed.begin_utc);
    assert_eq!(current.trusted_deadline(), fixed.deadline_utc);
}

#[test]
fn manual_closure_keeps_conflict_and_acknowledgement_across_unknowns() {
    let mut repo = fixture();
    let t = sync(&mut repo, &completed());
    change(&mut repo, &t, Change::SetState(State::Completed));
    let conflict = sync(&mut repo, &pending());
    assert!(conflict.attention());
    let mut ambiguous = pending();
    ambiguous["exam"]["status"] = json!("UNKNOWN");
    ambiguous["exam"]["endAt"] = Value::Null;
    let next = sync(&mut repo, &ambiguous);
    assert_uncertain_time(&next);
    assert_eq!(next.state, State::Completed);
    assert_eq!(next.platform_observed_state, Some(State::Pending));
    assert_eq!(
        next.platform_attention_token,
        conflict.platform_attention_token
    );
    assert!(next.attention());
    repo.set_notifications(true).unwrap();
    let claims = repo.claim(at(0)).unwrap();
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].kind, Kind::PlatformChanged);
    change(&mut repo, &next, Change::Acknowledge);
    for detail in [ambiguous, pending()] {
        let ack = sync(&mut repo, &detail);
        assert!(!ack.active());
        assert_eq!(ack.state, State::Completed);
        assert_eq!(
            ack.platform_attention_token,
            conflict.platform_attention_token
        );
        assert_eq!(
            ack.platform_attention_acknowledged_token,
            conflict.platform_attention_token
        );
    }
}

#[test]
fn reopening_preview_repairs_only_evidenced_rows_before_claim() {
    let dir = PathBuf::from(format!("freshness-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("preview.db");
    let mut repo = Repository::open(&path).unwrap();
    select(&mut repo);
    let selection = repo.selection().unwrap();
    let first = sync(&mut repo, &pending());
    repo.set_notifications(true).unwrap();
    drop(repo);

    // Simulate 0.4 copying the latest text and start while retaining an old deadline.
    let mut detail = pending();
    detail["exam"]["endAt"] = Value::Null;
    detail["problemSet"]["startAt"] = json!(at(8));
    let batch = read(Some(&selection), &detail).batch;
    let incoming = &batch.courses[0].rows[0].0;
    let mut old = first.clone();
    old.begin_utc = incoming.begin_utc;
    old.metadata.extend(incoming.metadata.clone());
    old.metadata.insert("FutureField".into(), json!({"v":[42]}));
    let store = |t: &Task| {
        let raw = serde_json::to_string(t).unwrap();
        let db = open_development_database(&path).unwrap();
        db.execute("UPDATE tasks SET payload=?1", [&raw]).unwrap();
        raw
    };
    let raw = store(&old);
    let mut repo = Repository::open(&path).unwrap();
    assert!(repo.claim(at(0)).unwrap().is_empty());
    assert!(repo.claim(at(8)).unwrap().is_empty());
    let corrected = repo.list().unwrap().pop().unwrap();
    assert_uncertain_time(&corrected);
    assert_eq!(corrected.begin_utc, Some(at(8)));
    assert_eq!(corrected.metadata["PtaPreviousDeadlineUtc"], json!(at(6)));
    assert_eq!(corrected.revision, first.revision);
    drop(repo);
    let saved: String = open_development_database(&path)
        .unwrap()
        .query_row("SELECT payload FROM tasks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(saved, raw);

    let load = |t: &Task| {
        store(t);
        Repository::open(&path)
            .unwrap()
            .list()
            .unwrap()
            .pop()
            .unwrap()
    };
    let mut unrecognized = old.clone();
    unrecognized
        .metadata
        .insert("NeedsVerification".into(), json!("true"));
    assert!(load(&unrecognized) == unrecognized);
    let mut inverted = first.clone();
    inverted.begin_utc = Some(at(8));
    inverted.overrides = overrides::BEGIN;
    let repaired = load(&inverted);
    assert_uncertain_time(&repaired);
    assert_eq!(repaired.begin_utc, inverted.begin_utc);
    old.begin_utc = first.begin_utc;
    let compatible = load(&old);
    assert_uncertain_time(&compatible);
    assert_eq!(compatible.deadline_utc, first.deadline_utc);
    old.overrides = overrides::DEADLINE;
    assert_eq!(load(&old).trusted_deadline(), Some(at(6)));

    // 0.4 also left Completed in place when only the latest status was unclear.
    let mut ambiguous = pending();
    ambiguous["exam"]["status"] = json!("UNKNOWN");
    let batch = read(Some(&selection), &ambiguous).batch;
    old.metadata
        .extend(batch.courses[0].rows[0].0.metadata.clone());
    old.overrides = 0;
    old.observe(Some(State::Completed), "explicit", at(-1));
    let review = load(&old);
    assert_eq!(review.state, State::NeedsReview);
    assert!(review.active());
    assert_eq!(review.trusted_deadline(), Some(at(6)));
    old.overrides = overrides::STATE;
    assert_eq!(load(&old).state, State::Completed);
    old.overrides = 0;
    old.metadata.remove("DisplayedTimeText");
    assert!(load(&old) == old);

    // END/true may describe an unsupported set. The last explicit observation
    // distinguishes stale completion from a fresh completion with missing time.
    let mut detail = completed();
    detail["problemSet"]["endAt"] = Value::Null;
    let batch = read(Some(&selection), &detail).batch;
    old.metadata
        .extend(batch.courses[0].rows[0].0.metadata.clone());
    old.metadata.insert("CollectedAtUtc".into(), json!(at(0)));
    old.updated_at_utc = at(1);
    assert_eq!(load(&old).state, State::NeedsReview);
    old.observe(Some(State::Completed), "explicit", at(1));
    let current = load(&old);
    assert_eq!(current.state, State::Completed);
    assert_uncertain_time(&current);

    let mut repo = Repository::open(&path).unwrap();
    let recovered = sync(&mut repo, &pending());
    assert_eq!(recovered.metadata["FutureField"], json!({"v":[42]}));
    drop(repo);
    let reopened = Repository::open(&path)
        .unwrap()
        .list()
        .unwrap()
        .pop()
        .unwrap();
    assert!(reopened == recovered);
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}
