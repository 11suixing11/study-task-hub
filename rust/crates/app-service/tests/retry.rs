use chrono::Utc;
use serde_json::{Value, json};
use study_task_app::{Protect, pta::*};
use study_task_store::{CourseStatus::*, *};

struct Vault;
impl Protect for Vault {
    fn seal(&self, _: &str) -> Result<Vec<u8>, StoreError> {
        Ok(vec![1])
    }
    fn open(&self, _: &[u8]) -> Result<String, StoreError> {
        unreachable!()
    }
}

fn data(url: &str) -> Result<Value, &'static str> {
    if url.ends_with("/current") {
        return Ok(json!({"user":{"id":"1"}}));
    }
    if url.contains("member-visible") {
        return Ok(json!({"total":4,"userGroups": (1..=4).map(|id| json!({
            "id":id,"name":format!("课程{id}"),"type":"STUDENT_USER"
        })).collect::<Vec<_>>()}));
    }
    if url.contains("filter=") {
        return Ok(json!({"total":0,"problemSets":[]}));
    }
    for i in 1..=4 {
        if url.contains(&format!("user-groups/{i}?")) {
            return Ok(json!({"total":1,"problemSets":[{"id":i,"name":"练习"}]}));
        }
        if url.ends_with(&format!("/{i}/exams")) {
            return Ok(json!({"problemSet":{"id":i,"name":"练习","type":"EXERCISE",
                "timeType":"ALWAYS_AVAILABLE"},"status":if i==4 {"UNKNOWN"} else {"READY"}}));
        }
    }
    panic!("unexpected request")
}

fn fixture() -> (Repository, Selection) {
    let mut repo = Repository::open(":memory:").unwrap();
    let now = Utc::now();
    let catalog = run(data, None, &Vault).catalog.unwrap();
    let sel = repo
        .select_pta(
            &Selection {
                keys: catalog.into_keys().collect(),
                automatic: true,
                ..Default::default()
            },
            now,
        )
        .unwrap();
    let batch = run(
        |url| {
            if url.contains("user-groups/2?") || url.ends_with("/3/exams") {
                Err(NETWORK)
            } else {
                data(url)
            }
        },
        Some(&sel),
        &Vault,
    )
    .batch;
    assert_eq!(repo.record_pta(&sel, &batch, now, now).unwrap(), 2);
    (repo, sel)
}

fn key(inbox: &SyncInbox, n: usize) -> &str {
    inbox
        .names
        .iter()
        .find(|(_, name)| **name == format!("课程{n}"))
        .unwrap()
        .0
}

#[test]
fn retries_only_failed_courses_and_combines_results_without_touching_successes() {
    let (mut repo, sel) = fixture();
    let now = Utc::now();
    let inbox = repo.pta_inbox().unwrap();
    assert_eq!(
        (
            inbox.count(Complete),
            inbox.count(Failed),
            inbox.count(Review)
        ),
        (1, 2, 1)
    );
    assert_eq!(inbox.retry(None).unwrap().keys().len(), 2);
    assert!(inbox.retry(Some(key(&inbox, 1))).is_none());
    assert!(inbox.retry(Some(key(&inbox, 4))).is_none());
    let single = inbox.retry(Some(key(&inbox, 2))).unwrap();
    let retry = run_scoped(
        |url| {
            if url.contains("/problem-sets/") {
                assert!(url.contains("user-groups/2?") || url.ends_with("/2/exams"));
            }
            data(url)
        },
        Some(&sel),
        Some(&single),
        &Vault,
    )
    .batch;
    assert_eq!(retry.requests, 7);
    assert_eq!(repo.record_pta(&sel, &retry, now, now).unwrap(), 1);
    assert!(matches!(
        repo.record_pta(&sel, &retry, now, now),
        Err(StoreError::Conflict)
    ));
    let next = repo.pta_inbox().unwrap();
    assert_eq!(
        (next.count(Complete), next.count(Failed), next.count(Review)),
        (2, 1, 1)
    );
    let latest = next.latest.as_ref().unwrap();
    assert!(latest.retry);
    assert_eq!((latest.targeted, latest.read, latest.saved), (1, 1, 1));
    let plan = next.retry(None).unwrap();
    assert!(plan.keys().contains(key(&inbox, 3)));
    let last = run_scoped(data, Some(&sel), Some(&plan), &Vault).batch;
    repo.record_pta(&sel, &last, now, now).unwrap();
    let all = repo.pta_inbox().unwrap();
    assert_eq!((all.count(Complete), all.count(Review)), (3, 1));
    assert!(all.retry(None).is_none());
    assert!(repo.selection().unwrap() == sel);
    let tasks = repo.list().unwrap();
    assert_eq!(tasks.len(), 4);
    assert!(tasks.iter().all(|t| t.revision == 1));
}

#[test]
fn global_failure_during_retry_keeps_coverage_and_full_failure_resets_it() {
    let (mut repo, sel) = fixture();
    let plan = repo.pta_inbox().unwrap().retry(None).unwrap();
    let now = Utc::now();
    let mut profiles = 0;
    let retry = run_scoped(
        |url| {
            if url.ends_with("/current") {
                profiles += 1;
                if profiles == 3 {
                    return Ok(json!({"user":{"id":"9"}}));
                }
            }
            data(url)
        },
        Some(&sel),
        Some(&plan),
        &Vault,
    )
    .batch;
    assert!(retry.courses.is_empty());
    assert_eq!(repo.record_pta(&sel, &retry, now, now).unwrap(), 0);
    let inbox = repo.pta_inbox().unwrap();
    assert_eq!(inbox.count(Failed), 2);
    assert_eq!(inbox.latest.unwrap().failed_stage, Some("账号复核".into()));
    let full = run(|_| Err(LOGIN), Some(&sel), &Vault).batch;
    repo.record_pta(&sel, &full, now, now).unwrap();
    let inbox = repo.pta_inbox().unwrap();
    assert!(inbox.courses.is_empty());
    assert!(inbox.retry(None).is_none());
    assert_eq!(inbox.latest.unwrap().issue.as_deref(), Some(LOGIN));
    assert_eq!(repo.list().unwrap().len(), 2);
}

#[test]
fn malformed_or_stale_retry_cannot_modify_tasks_settings_or_history() {
    let (mut repo, mut sel) = fixture();
    let inbox = repo.pta_inbox().unwrap();
    let plan = inbox.retry(None).unwrap();
    let now = Utc::now();
    let mut retry = run_scoped(data, Some(&sel), Some(&plan), &Vault).batch;
    let original = retry.courses.pop().unwrap();
    assert!(matches!(
        repo.record_pta(&sel, &retry, now, now),
        Err(StoreError::InvalidData)
    ));
    retry.courses.push(original);
    retry.courses[0].key = key(&inbox, 1).into();
    assert!(matches!(
        repo.record_pta(&sel, &retry, now, now),
        Err(StoreError::InvalidData)
    ));
    assert_eq!(repo.list().unwrap().len(), 2);
    assert!(!repo.pta_inbox().unwrap().latest.unwrap().retry);
    sel.automatic = false;
    sel = repo.select_pta(&sel, now).unwrap();
    assert_eq!(repo.pta_inbox().unwrap().count(Failed), 2);
    let stale = run_scoped(
        |_| panic!("stale scope hit network"),
        Some(&sel),
        Some(&plan),
        &Vault,
    );
    assert_eq!(stale.batch.requests, 0);
    assert!(matches!(
        repo.record_pta(&sel, &retry, now, now),
        Err(StoreError::Conflict)
    ));
    sel.keys.remove(key(&inbox, 1));
    repo.select_pta(&sel, now).unwrap();
    let reset = repo.pta_inbox().unwrap();
    assert!(reset.latest.is_none() && reset.courses.is_empty());
    assert_eq!(reset.names.len(), 3);
}

#[test]
fn review_does_not_hide_a_real_read_error_in_the_same_course() {
    let (_, sel) = fixture();
    let batch=run(|url| {
        if url.contains("user-groups/4?") {
            return Ok(json!({"total":2,"problemSets":[{"id":3,"name":"读取失败"},{"id":4,"name":"待核对"}]}));
        }
        if url.ends_with("/3/exams") {return Err(NETWORK)}
        data(url)
    },Some(&sel),&Vault).batch;
    let c = batch.courses.iter().find(|c| c.name == "课程4").unwrap();
    assert_eq!((c.observed, c.rows.len(), c.issue), (2, 1, Some(NETWORK)));
}
