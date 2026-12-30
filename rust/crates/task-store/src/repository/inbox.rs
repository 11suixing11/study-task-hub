//! A full read starts a new coverage window. Retries replace only the courses
//! they actually read. Keep the run counters independent of that merged view.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub const REVIEW: &str = "状态或时间待核对";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CourseStatus {
    Complete,
    Review,
    Failed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CourseHealth {
    /// Finish time of the most recently committed Complete result in this selection.
    pub last_complete: Option<DateTime<Utc>>,
    /// Trailing Failed results for this course. Review ends the streak.
    pub consecutive_failures: u32,
}

pub struct CourseResult {
    pub status: CourseStatus,
    pub observed: u32,
    pub saved: u32,
    pub issue: Option<String>,
    pub finished: DateTime<Utc>,
}

impl CourseResult {
    pub fn summary(&self) -> String {
        let status = self.issue.as_deref().unwrap_or("完整");
        if self.status == CourseStatus::Failed && self.observed == 0 {
            return format!("上次{status} · 未取得完整列表，已有任务保留");
        }
        format!(
            "上次{status} · 发现 {} 项 · 保存 {} 项",
            self.observed, self.saved
        )
    }
}

pub struct RunSummary {
    id: String,
    pub finished: DateTime<Utc>,
    pub retry: bool,
    pub targeted: u32,
    pub read: u32,
    pub requests: u32,
    pub saved: u32,
    pub issue: Option<String>,
    pub failed_stage: Option<String>,
}

pub struct SyncInbox {
    pub selection: Selection,
    pub latest: Option<RunSummary>,
    pub courses: BTreeMap<String, CourseResult>,
    /// Includes earlier reads in this selection even when the latest full run
    /// returned no course results. An absent key has no recorded read.
    pub health: BTreeMap<String, CourseHealth>,
    pub names: BTreeMap<String, String>,
}

/// Only a failed course from the current snapshot can be retried. A retry
/// never changes the saved selection or grants access to another course.
#[derive(Clone)]
pub struct RetryPlan {
    run: String,
    revision: i64,
    keys: BTreeSet<String>,
}
impl RetryPlan {
    pub fn keys(&self) -> &BTreeSet<String> {
        &self.keys
    }
    pub fn matches(&self, selection: &Selection) -> bool {
        self.revision == selection.revision && self.keys.is_subset(&selection.keys)
    }
    pub(super) fn current(&self, db: &Connection) -> Result<bool> {
        let latest = db
            .query_row(
                "SELECT id FROM sync_runs WHERE platform_id='pta' AND finished_utc IS NOT NULL
             ORDER BY rowid DESC LIMIT 1",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        Ok(latest.as_ref() == Some(&self.run))
    }
}

impl SyncInbox {
    pub fn count(&self, status: CourseStatus) -> usize {
        self.courses.values().filter(|c| c.status == status).count()
    }
    pub fn retry(&self, course: Option<&str>) -> Option<RetryPlan> {
        let run = self.latest.as_ref()?;
        let keys: BTreeSet<_> = self
            .courses
            .iter()
            .filter(|(key, c)| {
                c.status == CourseStatus::Failed && course.is_none_or(|k| k == key.as_str())
            })
            .map(|(k, _)| k.clone())
            .collect();
        (!keys.is_empty()).then(|| RetryPlan {
            run: run.id.clone(),
            revision: self.selection.revision,
            keys,
        })
    }
    pub fn summary(&self) -> Option<String> {
        let run = self.latest.as_ref()?;
        let time = run
            .finished
            .with_timezone(&chrono::Local)
            .format("%m-%d %H:%M");
        let status = run.issue.as_deref().unwrap_or(if run.retry {
            "重试完成"
        } else {
            "同步完成"
        });
        Some(format!(
            "{time} · {status}\n完整 {}/{} 门 · 本次保存 {} 项",
            self.count(CourseStatus::Complete),
            self.selection.keys.len(),
            run.saved
        ))
    }
}

fn timestamp(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<DateTime<Utc>> {
    let ms = row.get(index)?;
    DateTime::from_timestamp_millis(ms).ok_or(rusqlite::Error::IntegralValueOutOfRange(index, ms))
}

impl Repository {
    /// Reject a stale UI action before starting WebView. The writer checks
    /// the same snapshot again in its immediate transaction after the read.
    pub fn pta_request_current(&self, sel: &Selection, retry: Option<&RetryPlan>) -> Result<bool> {
        let tx = self.0.unchecked_transaction()?;
        if sel.keys.is_empty() || Selection::from_courses(&Courses::load(&tx, "pta")?)? != *sel {
            return Ok(false);
        }
        match retry {
            Some(plan) => Ok(plan.matches(sel) && plan.current(&tx)?),
            None => Ok(true),
        }
    }

    pub fn pta_inbox(&self) -> Result<SyncInbox> {
        let tx = self.0.unchecked_transaction()?;
        let settings = Courses::load(&tx, "pta")?;
        let selection = Selection::from_courses(&settings)?;
        let mut inbox = SyncInbox {
            names: selection
                .keys
                .iter()
                .filter_map(|key| {
                    Some((
                        key.clone(),
                        settings.value["PreviewNames"][key].as_str()?.to_owned(),
                    ))
                })
                .collect(),
            selection,
            latest: None,
            courses: BTreeMap::new(),
            health: BTreeMap::new(),
        };
        if inbox.selection.keys.is_empty() {
            return Ok(inbox);
        }
        // Version 0.2.0 has no revision or retry flag. Treat its latest batch
        // as a full read only if the enrolled set has not changed since.
        let since = settings.value["PreviewSinceRevision"].as_i64().unwrap_or(0);
        inbox.latest = tx.query_row(
            "SELECT id,finished_utc,coalesce(json_extract(coverage,'$.retry'),0),
                    json_extract(coverage,'$.selected'),json_extract(coverage,'$.read'),
                    json_extract(coverage,'$.requests'),
                    (SELECT coalesce(sum(saved_count),0) FROM sync_course_results WHERE sync_run_id=s.id),
                    error_code,json_extract(coverage,'$.failed_stage')
             FROM sync_runs s WHERE platform_id='pta' AND finished_utc IS NOT NULL
               AND coalesce(json_extract(coverage,'$.revision'),0)>=?
             ORDER BY rowid DESC LIMIT 1",
            [since],
            |r| {
                Ok(RunSummary {
                    id: r.get(0)?,
                    finished: timestamp(r,1)?,
                    retry: r.get(2)?,
                    targeted: r.get(3)?,
                    read: r.get(4)?,
                    requests: r.get(5)?,
                    saved: r.get(6)?,
                    issue: r.get(7)?,
                    failed_stage: r.get(8)?,
                })
            },
        ).optional()?;
        if inbox.latest.is_none() {
            return Ok(inbox);
        }
        // Health spans the selection. Only the latest full run (even one with
        // no course rows) and its retries can supply coverage and retry targets.
        let mut stmt = tx.prepare(
            "SELECT c.course_key,c.observed_count,c.saved_count,c.error_code,
                    s.finished_utc,c.result,
                    coalesce(s.rowid >= (
                        SELECT rowid FROM sync_runs
                        WHERE platform_id='pta' AND finished_utc IS NOT NULL
                          AND coalesce(json_extract(coverage,'$.retry'),0)=0
                          AND coalesce(json_extract(coverage,'$.revision'),0)>=?1
                        ORDER BY rowid DESC LIMIT 1),0) AS in_window
             FROM sync_runs s JOIN sync_course_results c ON c.sync_run_id=s.id
             WHERE s.platform_id='pta' AND s.finished_utc IS NOT NULL
               AND coalesce(json_extract(s.coverage,'$.revision'),0)>=?1
             ORDER BY s.rowid DESC",
        )?;
        let mut rows = stmt.query([since])?;
        // Walk backwards in commit order. After a Review keep looking for a
        // Complete, but stop counting failures. A Complete settles both fields.
        let mut pending: BTreeMap<_, _> = inbox
            .selection
            .keys
            .iter()
            .map(|key| (key.as_str(), true))
            .collect();
        while !pending.is_empty() {
            let Some(r) = rows.next()? else { break };
            let key = r.get::<_, String>(0)?;
            let Some(count_failures) = pending.get_mut(key.as_str()) else {
                continue;
            };
            let issue = r.get::<_, Option<String>>(3)?;
            let status = match (r.get::<_, String>(5)?.as_str(), issue.as_deref()) {
                ("ok", None) => CourseStatus::Complete,
                ("review" | "partial", Some(REVIEW)) => CourseStatus::Review,
                _ => CourseStatus::Failed,
            };
            let finished = timestamp(r, 4)?;
            let health = inbox.health.entry(key.clone()).or_default();
            match status {
                CourseStatus::Complete => {
                    health.last_complete = Some(finished);
                    pending.remove(key.as_str());
                }
                CourseStatus::Review => *count_failures = false,
                CourseStatus::Failed if *count_failures => {
                    health.consecutive_failures = health.consecutive_failures.saturating_add(1);
                }
                CourseStatus::Failed => {}
            }
            if !r.get::<_, bool>(6)? || inbox.courses.contains_key(&key) {
                continue;
            }
            inbox.courses.insert(
                key,
                CourseResult {
                    status,
                    observed: r.get(1)?,
                    saved: r.get(2)?,
                    issue,
                    finished,
                },
            );
        }
        Ok(inbox)
    }

    pub fn course_results(&self) -> Result<HashMap<String, String>> {
        Ok(self
            .pta_inbox()?
            .courses
            .into_iter()
            .map(|(key, c)| (key, c.summary()))
            .collect())
    }
    pub fn last_run(&self) -> Result<Option<String>> {
        Ok(self.pta_inbox()?.summary())
    }
}
