//! Exercise the real PTA reader and store without opening a browser or profile.
use super::*;
use serde_json::{Value, json};
use study_task_app::pta;
use study_task_store::{RetryPlan, Selection};

const GRAPH_TITLE: &str = "图的遍历与最短路径";

pub enum Scenario {
    Full,
    Partial,
    Missing { keep_failure: bool },
    Retry(RetryPlan),
}

pub(super) fn can_simulate_missing(tasks: &[Task], selection: &Selection) -> bool {
    // The fixture's original title survives local title and course edits.
    tasks.iter().any(|task| {
        task.source == Source::Pta
            && selection.keys.contains(&task.recording_course_key)
            && !task.missing_from_platform()
            && task.metadata.get("PlatformTitle").and_then(Value::as_str) == Some(GRAPH_TITLE)
    })
}

pub fn sync(repo: &mut Repository, scenario: &Scenario) -> Result<(), StoreError> {
    let now = Utc::now();
    let partial = matches!(scenario, Scenario::Partial);
    let fail_network = partial || matches!(scenario, Scenario::Missing { keep_failure: true });
    let mut sel = repo.selection()?;
    let multi = partial || sel.keys.len() > 1;
    let read = |url: &str| -> Result<Value, &'static str> {
        if url.ends_with("/current") {
            return Ok(json!({"user":{"id":"1"}}));
        }
        if url.contains("member-visible") {
            let mut classes = vec![json!({"id":"42","name":"算法设计","type":"STUDENT_USER"})];
            if multi {
                classes.push(json!({"id":"43","name":"计算机网络","type":"STUDENT_USER"}));
                classes.push(json!({"id":"44","name":"操作系统","type":"STUDENT_USER"}));
            }
            return Ok(json!({"total":classes.len(),"userGroups":classes}));
        }
        if url.contains("filter=") {
            return Ok(json!({"total":0,"problemSets":[]}));
        }
        let sets = [
            json!({"id":"81","name":GRAPH_TITLE,"type":"EXERCISE","timeType":"FIXED_TIME","startAt":now-TimeDelta::hours(5),"endAt":now+TimeDelta::hours(4)}),
            json!({"id":"82","name":"排序算法随堂练习","type":"EXERCISE","timeType":"ALWAYS_AVAILABLE"}),
            json!({"id":"83","name":"子网划分练习","type":"EXERCISE","timeType":"FIXED_TIME","startAt":now-TimeDelta::hours(2),"endAt":now+TimeDelta::hours(48)}),
            json!({"id":"84","name":"进程调度互评","type":"PEER_REVIEW","timeType":"ALWAYS_AVAILABLE"}),
        ];
        if url.contains("user-groups/42?") {
            let algorithms = if matches!(scenario, Scenario::Missing { .. }) {
                &sets[1..2]
            } else {
                &sets[..2]
            };
            return Ok(json!({"total":algorithms.len(),"problemSets":algorithms}));
        }
        if url.contains("user-groups/43?") {
            return Ok(json!({"total":1,"problemSets":[sets[2]]}));
        }
        if url.contains("user-groups/44?") {
            return Ok(json!({"total":1,"problemSets":[sets[3]]}));
        }
        if url.ends_with("/83/exams") && !fail_network {
            return Ok(json!({"problemSet":sets[2],"status":"READY"}));
        }
        if url.ends_with("/84/exams") {
            return Ok(json!({"problemSet":sets[3],"status":"READY"}));
        }
        if url.ends_with("/81/exams") {
            return Ok(json!({"problemSet":sets[0],"status":"READY"}));
        }
        if url.ends_with("/82/exams") {
            return Ok(
                json!({"problemSet":sets[1],"exam":{"id":"2","userId":"1","problemSetId":"82","ended":true,"status":"END"}}),
            );
        }
        Err(pta::NETWORK)
    };
    if sel.keys.is_empty() || partial {
        let catalog = pta::run(read, None, &system::Local)
            .catalog
            .ok_or(StoreError::InvalidData)?;
        sel.keys = catalog.into_keys().collect();
        sel = repo.select_pta(&sel, now)?;
    }
    let scope = match scenario {
        Scenario::Retry(plan) => Some(plan),
        _ => None,
    };
    let report = pta::run_scoped(read, Some(&sel), scope, &system::Local);
    repo.record_pta(&sel, &report.batch, now, Utc::now())?;
    Ok(())
}
