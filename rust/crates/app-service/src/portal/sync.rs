use super::{Course, Report, Row, catalog, key, rows, task};
use crate::Protect;
use chrono::Utc;
use serde_json::Value;
use std::collections::BTreeMap;
use study_task_store::{CourseBatch, REVIEW, Selection};

const MAX_REQUESTS: usize = 600;
const GLOBAL_ERRORS: &[&str] = &["需要重新登录", "页面访问受限", "请求过于频繁", "已取消"];
const MISSING: &str = "已选课程未出现在当前目录，请复核选课";
const PROTECTION: &str = "无法保护任务地址";

fn assemble(
    id: &str,
    course: &Course,
    items: Vec<Row>,
    protect: &impl Protect,
    batch: &mut CourseBatch,
) -> Result<(), &'static str> {
    batch.observed = items.len();
    // rows() enforces the whole-course cap after checking the limit on each page.
    let now = Utc::now();
    let mut staged = Vec::with_capacity(items.len());
    let mut review = false;
    for row in items {
        let t = task(id, course, &row, now)?;
        let link = protect
            .seal(&row.url)
            .ok()
            .filter(|bytes| !bytes.is_empty())
            .ok_or(PROTECTION)?;
        review |= t.needs_verification();
        staged.push((t, link));
    }
    // 整门课的任务和受保护链接全部就绪后再写入批次。
    batch.rows = staged;
    batch.issue = review.then_some(REVIEW);
    Ok(())
}

pub fn run(
    id: &str,
    selection: Option<&Selection>,
    protect: &impl Protect,
    mut fetch: impl FnMut(&str, &str) -> Result<Value, &'static str>,
) -> Result<Report, &'static str> {
    let mut report = Report::default();
    let mut read = |url: &str, mode: &str| {
        if report.batch.requests >= MAX_REQUESTS {
            return Err("达到请求上限");
        }
        report.batch.requests += 1;
        fetch(url, mode).map_err(|issue| {
            if GLOBAL_ERRORS.contains(&issue) {
                issue
            } else {
                "官网页面读取失败"
            }
        })
    };

    let courses = catalog(id, &mut read)?;
    let mut by_key = BTreeMap::new();
    for course in &courses {
        if course.name.contains("//") {
            return Err("课程名称包含链接");
        }
        if course.key != key(id, "course", &course.url)
            || by_key.insert(course.key.as_str(), course).is_some()
        {
            return Err("课程目录标识冲突，请复核选课");
        }
        report
            .catalog
            .insert(course.key.clone(), course.name.clone());
    }
    let Some(selection) = selection else {
        return Ok(report);
    };

    for selected in &selection.keys {
        let mut batch = CourseBatch {
            key: selected.clone(),
            // 可见列表不能证明旧任务已从平台消失。
            membership_complete: false,
            ..Default::default()
        };
        if let Some(&course) = by_key.get(selected.as_str()) {
            batch.name.clone_from(&course.name);
            let result = rows(id, course, &mut |url, mode| {
                let target = key(id, "course", url);
                if target != course.key && by_key.contains_key(target.as_str()) {
                    return Err("任务列表指向其他课程，请复核");
                }
                read(url, mode)
            })
            .and_then(|items| assemble(id, course, items, protect, &mut batch));
            if let Err(issue) = result {
                // 浏览器或列表解码都可能报告全局失效，不能继续访问下一门课。
                if GLOBAL_ERRORS.contains(&issue) {
                    return Err(issue);
                }
                batch.issue = Some(issue);
            }
        } else {
            batch.issue = Some(MISSING);
        }
        report.batch.courses.push(batch);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::{MISSING, PROTECTION, Protect, REVIEW, Selection, Value, key, run};
    use serde_json::json;
    use study_task_store::StoreError;

    const ID: &str = "chaoxing";
    const FIRST: &str = "https://mooc1.chaoxing.com/course/101";
    const SECOND: &str = "https://mooc1.chaoxing.com/course/102";
    const OTHER: &str = "https://mooc1.chaoxing.com/course/103";

    struct Vault;

    impl Protect for Vault {
        fn seal(&self, address: &str) -> Result<Vec<u8>, StoreError> {
            if address.ends_with("/2") {
                return Err(StoreError::Protection);
            }
            Ok(vec![7])
        }

        fn open(&self, _: &[u8]) -> Result<String, StoreError> {
            unreachable!()
        }
    }

    fn directory() -> Value {
        json!({"status":"ok", "rows":[
            {"name":"示例课程", "url":FIRST},
            {"name":"示例课程", "url":SECOND},
            {"name":"示例课程", "url":OTHER}
        ]})
    }

    #[test]
    fn catalog_only_never_reads_tasks_or_echoes_fetch_errors() {
        let report = run(ID, None, &Vault, |_, mode| {
            assert_eq!(mode, "courses");
            Ok(directory())
        })
        .unwrap();
        assert_eq!(report.catalog.len(), 3);
        assert_eq!(report.batch.requests, 1);
        assert!(report.batch.courses.is_empty());

        let failed = run(ID, None, &Vault, |_, _| Err("合成页面原文"));
        assert_eq!(failed.err(), Some("官网页面读取失败"));
    }

    #[test]
    fn global_errors_stop_before_the_next_course() {
        let selection = Selection {
            keys: [FIRST, SECOND].map(|url| key(ID, "course", url)).into(),
            ..Default::default()
        };
        for (response, expected) in [
            (Ok(json!({"status":"login"})), "需要重新登录"),
            (Ok(json!({"status":"blocked"})), "页面访问受限"),
            (Err("需要重新登录"), "需要重新登录"),
            (Err("页面访问受限"), "页面访问受限"),
            (Err("请求过于频繁"), "请求过于频繁"),
            (Err("已取消"), "已取消"),
        ] {
            let mut calls = 0;
            let result = run(ID, Some(&selection), &Vault, |_, mode| {
                calls += 1;
                if mode == "courses" {
                    Ok(directory())
                } else {
                    response.clone()
                }
            });
            assert_eq!(result.err(), Some(expected));
            assert_eq!(calls, 2);
        }
    }

    #[test]
    fn only_selected_courses_are_read_and_committed_independently() {
        let first = key(ID, "course", FIRST);
        let second = key(ID, "course", SECOND);
        let missing = "0".repeat(64);
        let selection = Selection {
            keys: [first.clone(), second.clone(), missing.clone()].into(),
            ..Default::default()
        };
        let report = run(ID, Some(&selection), &Vault, |url, mode| {
            if mode == "courses" {
                return Ok(directory());
            }
            assert!(url == FIRST || url == SECOND);
            let row = |n| {
                json!({
                    "title":"示例任务", "state":"待核实", "begin":"", "deadline":"",
                    "url":format!("https://mooc1.chaoxing.com/task/{n}")
                })
            };
            let mut items = vec![row(1)];
            if url == FIRST {
                items.push(row(2));
            }
            Ok(json!({"status":"ok", "rows":items}))
        })
        .unwrap();

        let courses = &report.batch.courses;
        assert_eq!(report.batch.requests, 3);
        assert_eq!(courses.len(), 3);
        assert!(courses.iter().all(|c| !c.membership_complete));
        let failed = courses.iter().find(|c| c.key == first).unwrap();
        assert_eq!(failed.issue, Some(PROTECTION));
        assert_eq!(failed.observed, 2);
        assert!(failed.rows.is_empty());
        let saved = courses.iter().find(|c| c.key == second).unwrap();
        assert_eq!(saved.issue, Some(REVIEW));
        assert_eq!(saved.rows.len(), 1);
        assert_eq!(saved.rows[0].1, vec![7]);
        let absent = courses.iter().find(|c| c.key == missing).unwrap();
        assert_eq!(absent.issue, Some(MISSING));
        assert!(absent.rows.is_empty());
    }
}
