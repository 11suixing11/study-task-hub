use chrono::{TimeDelta, Utc};
use serde_json::{Value as V, json};
use study_task_app::{pta::*, *};
use study_task_domain::*;
use study_task_store::*;
struct Vault;
impl Protect for Vault {
    fn seal(&self, s: &str) -> Result<Vec<u8>, StoreError> {
        assert!(s.starts_with("https://pintia.cn/problem-sets/"));
        assert!(s.ends_with("/exam/overview"));
        Ok(vec![3, 1, 2])
    }
    fn open(&self, _: &[u8]) -> Result<String, StoreError> {
        Err(StoreError::Protection)
    }
}
fn get(url: &str) -> Result<V, &'static str> {
    assert!(
        url.starts_with("https://pintia.cn/api/")
            || url == "https://passport.pintia.cn/api/u/current"
    );
    Ok(if url.ends_with("/current") {
        json!({"user":{"id":"111222333"}})
    } else if url.contains("member-visible") {
        json!({"total":1,"userGroups":[{"id":"64","type":"STUDENT_USER","name":"数据结构"}]})
    } else if url.contains("filter=") {
        json!({"total":0,"problemSets":[]})
    } else if url.contains("user-groups/64?") {
        json!({"total":1,"problemSets":[{"id":"123","name":"队列"}]})
    } else {
        assert!(url.ends_with("/123/exams"));
        json!({"problemSet":{"id":"123","name":"队列","type":"EXERCISE","timeType":"FIXED_TIME","startAt":"2026-10-01T00:00:00Z","endAt":"2027-03-02T00:00:00Z"},"exam":{"id":"456","problemSetId":"123","userId":"111222333","status":"PROCESSING","endAt":"2027-01-02T00:00:00Z","answer":"PRIVATE_CONTENT"}})
    })
}
fn selected() -> Selection {
    let r = run(get, None, &Vault);
    assert_eq!(r.batch.requests, 4);
    assert!(r.batch.courses.is_empty());
    Selection {
        keys: r.catalog.unwrap().into_keys().collect(),
        automatic: true,
        ..Default::default()
    }
}
#[test]
fn sync_merge_revision_and_private_fields() {
    let now = Utc::now();
    let mut repo = Repository::open(":memory:").unwrap();
    let sel = repo.select_pta(&selected(), now).unwrap();
    repo.set_notifications(true).unwrap();
    let r = run(get, Some(&sel), &Vault);
    assert_eq!(r.batch.requests, 7);
    assert_eq!(repo.record_pta(&sel, &r.batch, now, now).unwrap(), 1);
    assert!(repo.last_run().unwrap().unwrap().contains("完整 1/1"));
    let t = repo.list().unwrap().pop().unwrap();
    assert_eq!(t.state, State::Pending);
    assert_eq!(
        t.trusted_deadline().unwrap().to_rfc3339(),
        "2027-01-02T00:00:00+00:00"
    );
    let payload = serde_json::to_string(&t).unwrap();
    for forbidden in ["111222333", "PRIVATE_CONTENT", "pintia.cn"] {
        assert!(!payload.contains(forbidden))
    }
    assert_eq!(repo.link(&t).unwrap(), Some(vec![3, 1, 2]));
    let mut draft = Draft::from(&t);
    draft.title = "保留".into();
    draft.deadline_utc = Some(now + TimeDelta::hours(7));
    repo.change_with_link(&t.id, 1, Change::Edit(draft.clone()), LinkEdit::Remove, now)
        .unwrap();
    repo.change(&t.id, 2, Change::SetState(State::Completed), now)
        .unwrap();
    repo.record_pta(&sel, &r.batch, now, now).unwrap();
    let tasks = repo.list().unwrap();
    assert_eq!(tasks.len(), 1);
    let task = &tasks[0];
    assert_eq!(task.title, "保留");
    assert_eq!(task.deadline_utc, draft.deadline_utc);
    assert_eq!(task.state, State::Completed);
    assert!(repo.link(task).unwrap().is_none());
    let mut next = sel.clone();
    next.keys.clear();
    repo.select_pta(&next, now).unwrap();
    assert!(!repo.selection().unwrap().automatic);
    assert!(matches!(
        repo.record_pta(&sel, &r.batch, now, now),
        Err(StoreError::Conflict)
    ));
    assert_eq!(repo.list().unwrap().len(), 1);
}
#[test]
fn unknown_status_and_explicit_end() {
    for ended in [false, true] {
        let r = run(
            |url| {
                let mut v = get(url)?;
                if url.ends_with("exams") {
                    v["exam"]["status"] = json!("END");
                    v["exam"]["ended"] = json!(ended);
                }
                Ok(v)
            },
            Some(&selected()),
            &Vault,
        );
        let c = &r.batch.courses[0];
        let t = &c.rows[0].0;
        if ended {
            assert_eq!(t.state, State::Completed);
            assert!(c.issue.is_none());
            assert!(t.deadline_utc.unwrap().to_rfc3339().starts_with("2027-03"));
        } else {
            assert_eq!(t.state, State::NeedsReview);
            assert!(c.issue.is_some())
        }
    }
}
#[test]
fn errors_are_not_empty() {
    for err in [CANCEL, LIMIT, NETWORK, LOGIN] {
        let r = run(|_| Err(err), Some(&selected()), &Vault);
        assert_eq!(r.batch.issue, Some(err));
        assert!(r.catalog.is_none());
    }
    for v in [
        json!({}),
        json!({"userGroups":[],"total":1}),
        json!({"userGroups":[{"name":"bad"}],"total":1}),
    ] {
        let r = run(
            |u| {
                if u.contains("member-visible") {
                    Ok(v.clone())
                } else {
                    get(u)
                }
            },
            None,
            &Vault,
        );
        assert!(r.batch.issue.is_some());
        assert!(r.catalog.is_none());
    }
    let empty = run(
        |u| {
            if u.contains("member-visible") {
                Ok(json!({"userGroups":[],"total":0}))
            } else {
                get(u)
            }
        },
        None,
        &Vault,
    );
    assert!(empty.batch.issue.is_none());
    assert!(empty.catalog.unwrap().is_empty());
    let expired = run(
        |_| Ok(json!({"error":{"code":"USER_NOT_LOGGED_IN"}})),
        None,
        &Vault,
    );
    assert_eq!(expired.batch.issue, Some(LOGIN));
}
#[test]
fn account_rechecked_and_partial_failures_visible() {
    let mut count = 0;
    let r = run(
        |url| {
            if url.ends_with("current") {
                count += 1;
                if count == 3 {
                    return Ok(json!({"user":{"id":"5"}}));
                }
            }
            get(url)
        },
        Some(&selected()),
        &Vault,
    );
    assert!(r.batch.issue.is_some());
    assert!(r.batch.courses.is_empty());
    let r = run(
        |u| {
            if u.ends_with("exams") {
                Err(NETWORK)
            } else {
                get(u)
            }
        },
        Some(&selected()),
        &Vault,
    );
    let c = &r.batch.courses[0];
    assert_eq!(c.observed, 1);
    assert!(c.rows.is_empty());
    assert_eq!(c.issue, Some(NETWORK));
}
#[test]
fn pages_and_duplicate_guard() {
    for (total, duplicate) in [(13, false), (24, true), (1201, false)] {
        let mut page = 0;
        let report = run(
            |u| {
                if !u.contains("member-visible") {
                    return get(u);
                }
                assert!(u.contains(&format!("page={page}&")));
                let base = if duplicate { 0 } else { page * 12 };
                page += 1;
                let rows: Vec<_> = (base + 1..=total.min(base + 12))
                    .map(|i| json!({"id":i,"type":"LEGACY","name":"课"}))
                    .collect();
                Ok(json!({"total":total,"userGroups":rows}))
            },
            None,
            &Vault,
        );
        if total == 13 {
            assert_eq!(report.catalog.unwrap().len(), 13)
        } else if duplicate {
            assert!(report.batch.issue.unwrap().contains("重复"))
        } else {
            assert_eq!(page, 100);
            assert!(report.batch.issue.unwrap().contains("分页上限"))
        }
    }
}
#[test]
fn links_restricted_to_platform_https() {
    for bad in [
        "javascript:1",
        "https://pintia.cn.evil.invalid/",
        "http://pintia.cn/",
        "https://pta@pintia.cn/",
        "https://pintia.cn:80/",
        "https://pintia.cn/\n",
        "https://chaoxing.com/",
        "file:///x",
    ] {
        assert!(official("pta", bad).is_err())
    }
    official("pta", "https://pintia.cn/problem-sets/123/exam/overview").unwrap();
    official("chaoxing", "https://mooc1.chaoxing.com/work/view?id=6").unwrap();
}
#[test]
fn hidden_classes_only_fall_back_on_explicit_denial() {
    for err in [DENIED, NETWORK] {
        let r = run(
            |u| {
                if u.contains("member-visible") {
                    return Ok(json!({"total":0,"userGroups":[]}));
                }
                if u.contains("filter=") {
                    return Ok(
                        json!({"total":1,"problemSets":[{"id":"123","name":"队列"}],"userGroupsByProblemSetId":{"123":{"items":[{"id":"64","name":"数据结构","type":"LEGACY"}]}}}),
                    );
                }
                if u.contains("user-groups/64?") {
                    return Err(err);
                }
                get(u)
            },
            Some(&selected()),
            &Vault,
        );
        let c = &r.batch.courses[0];
        assert_eq!(c.rows.len(), usize::from(err == DENIED));
        assert_eq!(c.issue, (err == NETWORK).then_some(NETWORK));
    }
}
#[test]
fn partial_or_empty_does_not_erase_tasks() {
    let mut repo = Repository::open(":memory:").unwrap();
    let now = Utc::now();
    let sel = repo.select_pta(&selected(), now).unwrap();
    let batch = run(get, Some(&sel), &Vault).batch;
    repo.record_pta(&sel, &batch, now, now).unwrap();
    for (i, partial) in [true, false].into_iter().enumerate() {
        let b = run(
            |u| {
                if u.contains("user-groups/64?") {
                    if partial {
                        Err(NETWORK)
                    } else {
                        Ok(json!({"total":0,"problemSets":[]}))
                    }
                } else {
                    get(u)
                }
            },
            Some(&sel),
            &Vault,
        )
        .batch;
        let later = now + TimeDelta::seconds(1 + i as i64);
        assert_eq!(repo.record_pta(&sel, &b, now, later).unwrap(), 0);
        assert_eq!(repo.list().unwrap().len(), 1);
        let results = repo.course_results().unwrap();
        assert_eq!(results.values().next().unwrap().contains(NETWORK), partial);
        assert_eq!(
            repo.last_run().unwrap().unwrap().contains("完整 1/1"),
            !partial
        );
    }
}
#[test]
fn app_delivery_merges_due_claims_and_stops_after_acceptance() {
    let now = Utc::now();
    let mut repo = Repository::open(":memory:").unwrap();
    repo.set_notifications(true).unwrap();
    for i in 0..2 {
        repo.create(
            Draft {
                title: i.to_string(),
                platform_id: "pta".into(),
                deadline_kind: DeadlineKind::Known,
                deadline_utc: Some(now + TimeDelta::hours(2)),
                ..Default::default()
            },
            now,
        )
        .unwrap();
    }
    assert_eq!(
        deliver(&mut repo, now, |_, body| body.contains("2 条提醒")).unwrap(),
        Some(true)
    );
    assert_eq!(
        deliver(&mut repo, now, |_, _| panic!("duplicated")).unwrap(),
        None
    );
}
