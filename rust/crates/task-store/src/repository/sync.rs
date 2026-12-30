use super::*;
use merge::merge;
use std::collections::BTreeSet;
use study_task_domain::{Plan, overrides::LINK};

mod history;
pub(super) mod merge;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub revision: i64,
    pub keys: BTreeSet<String>,
    pub automatic: bool,
}
#[derive(Default)]
pub struct CourseBatch {
    pub key: String,
    pub name: String,
    pub rows: Vec<(Task, Vec<u8>)>,
    pub observed: usize,
    /// The class list was authoritative and every listed set was read.
    pub membership_complete: bool,
    pub issue: Option<&'static str>,
}
#[derive(Default)]
pub struct SyncBatch {
    pub courses: Vec<CourseBatch>,
    pub requests: usize,
    pub issue: Option<&'static str>,
    pub failed_stage: Option<&'static str>,
    pub retry: Option<RetryPlan>,
}
fn selection(db: &Connection) -> Result<Selection> {
    Selection::from_courses(&Courses::load(db, "pta")?)
}
impl Selection {
    pub(super) fn from_courses(c: &Courses) -> Result<Selection> {
        let mut sel = Selection {
            revision: c.value["Revision"].as_i64().unwrap_or(0),
            ..Default::default()
        };
        // Explicit opt-in in this preview. Legacy course settings do not grant network access.
        if c.confirmed && c.value["PreviewPta"].as_bool() == Some(true) {
            if c.value
                .get("PreviewNames")
                .is_some_and(|names| !names.is_object())
            {
                return Err(StoreError::InvalidData);
            }
            sel.automatic = c.value["PreviewAuto"].as_bool() == Some(true);
            sel.keys = serde_json::from_value(c.value["PreviewClasses"].clone())
                .map_err(|_| StoreError::InvalidData)?;
        }
        Ok(sel)
    }
}
impl Repository {
    pub fn selection(&self) -> Result<Selection> {
        selection(&self.0)
    }
    pub fn select_pta(&mut self, sel: &Selection, now: DateTime<Utc>) -> Result<Selection> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut c = Courses::load(&tx, "pta")?;
        let previous = Selection::from_courses(&c)?;
        if previous.revision != sel.revision {
            return Err(StoreError::Conflict);
        }
        let mut keys = sel.keys.clone();
        let tasks = {
            let mut s =
                tx.prepare("SELECT * FROM tasks WHERE json_extract(payload,'$.PlatformId')='pta'")?;
            s.query_map([], decode_task)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for t in tasks {
            let t = t.ok_or(StoreError::InvalidData)?;
            if t.source == Source::Manual {
                keys.insert(t.course_key());
            }
            reconcile(&tx, &t, now, keys.contains(&t.course_key()))?;
        }
        c.value["SelectionConfirmed"] = json!(true);
        c.value["RecordAllCourses"] = json!(false);
        c.value["HideUnselectedTasks"] = json!(false);
        c.value["SelectedCourseKeys"] = json!(keys);
        c.value["PreviewClasses"] = json!(sel.keys);
        c.value["PreviewPta"] = json!(true);
        c.value["PreviewAuto"] = json!(sel.automatic && !sel.keys.is_empty());
        c.value["Revision"] = json!(sel.revision.checked_add(1).ok_or(StoreError::InvalidData)?);
        if previous.keys != sel.keys {
            c.value["PreviewSinceRevision"] = c.value["Revision"].clone();
            if let Some(names) = c
                .value
                .get_mut("PreviewNames")
                .and_then(Value::as_object_mut)
            {
                names.retain(|key, _| sel.keys.contains(key));
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO settings VALUES('course-recording:pta',?)",
            [c.value.to_string()],
        )?;
        let result = selection(&tx)?;
        tx.commit()?;
        Ok(result)
    }
    pub fn record_pta(
        &mut self,
        sel: &Selection,
        batch: &SyncBatch,
        started: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<usize> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut settings = Courses::load(&tx, "pta")?;
        if Selection::from_courses(&settings)? != *sel || sel.keys.is_empty() {
            return Err(StoreError::Conflict);
        }
        let targets = if let Some(plan) = &batch.retry {
            if !plan.matches(sel) || !plan.current(&tx)? {
                return Err(StoreError::Conflict);
            }
            plan.keys()
        } else {
            &sel.keys
        };
        // The reader either reports exactly one result per requested course,
        // or discards the entire batch on a global failure (e.g. identity change).
        let reported: BTreeSet<_> = batch.courses.iter().map(|c| c.key.clone()).collect();
        if batch.issue.is_some() && !reported.is_empty()
            || batch.issue.is_none()
                && (reported != *targets || batch.courses.len() != targets.len())
        {
            return Err(StoreError::InvalidData);
        }
        let notify = delivery::enabled(&tx)?;
        let run: String = tx.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0))?;
        let mut total = 0;
        let problem = batch.issue.or_else(|| {
            batch
                .courses
                .iter()
                .filter_map(|c| c.issue)
                .min_by_key(|issue| *issue == REVIEW)
        });
        let result = if problem.is_none() {
            "ok"
        } else if batch.courses.is_empty() {
            "failed"
        } else {
            "partial"
        };
        let coverage = json!({"selected":targets.len(),"read":batch.courses.len(),
            "requests":batch.requests,"revision":sel.revision,"retry":batch.retry.is_some(),
            "failed_stage":batch.failed_stage});
        tx.execute(
            "INSERT INTO sync_runs VALUES(?,'pta',?,?,?,?,?)",
            params![
                run,
                started.timestamp_millis(),
                now.timestamp_millis(),
                result,
                coverage.to_string(),
                problem
            ],
        )?;
        let mut seen = BTreeSet::new();
        for course in &batch.courses {
            // Course labels are private selection data, never part of diagnostics.
            if !course.name.is_empty() {
                settings.value["PreviewNames"][&course.key] = json!(course.name);
            }
            let mut saved = 0;
            for (incoming, link) in &course.rows {
                let key = incoming
                    .source_key
                    .as_deref()
                    .ok_or(StoreError::InvalidData)?;
                if incoming.platform_id != "pta"
                    || incoming.source != Source::Pta
                    || incoming.course_key() != course.key
                    || key.is_empty()
                    || !seen.insert(key)
                    || link.is_empty()
                {
                    return Err(StoreError::InvalidData);
                }
                let previous = tx
                    .query_row("SELECT * FROM tasks WHERE source_key=?", [key], decode_task)
                    .optional()?
                    .map(|task| task.ok_or(StoreError::InvalidData))
                    .transpose()?;
                let mut t = match &previous {
                    Some(old) => merge(old.clone(), incoming, now)?,
                    None => incoming.clone(),
                };
                // One successfully read task proves its presence even in a partial batch.
                t.metadata.remove("PtaMissing");
                let changed = tx.execute(
                    "INSERT INTO tasks(id,revision,source_key,payload,protected_link)
                     VALUES(?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET
                     revision=excluded.revision,payload=excluded.payload,
                     protected_link=CASE WHEN ? THEN tasks.protected_link
                                         ELSE excluded.protected_link END
                     WHERE tasks.source_key=excluded.source_key",
                    params![
                        t.id,
                        t.revision,
                        t.source_key,
                        encode(&t)?,
                        link,
                        t.overrides & LINK != 0
                    ],
                )?;
                if changed != 1 {
                    return Err(StoreError::Conflict);
                }
                timeline::record(&tx, previous.as_ref(), &t, EventOrigin::Sync)?;
                reconcile(&tx, &t, now, true)?;
                if previous.is_none() && t.active() && notify {
                    let p = Plan::new_task(&t, now);
                    tx.execute(
                        "INSERT INTO reminders(id,task_id,kind,due_utc) VALUES(?,?,0,?)",
                        params![p.id, t.id, p.due_ms],
                    )?;
                }
                saved += 1;
            }
            tx.execute(
                "INSERT INTO sync_course_results VALUES(?,?,?,?,?,?)",
                params![
                    run,
                    course.key,
                    match course.issue {
                        Some(REVIEW) => "review",
                        Some(_) => "partial",
                        None => "ok",
                    },
                    course.observed as i64,
                    saved as i64,
                    course.issue
                ],
            )?;
            total += saved;
        }
        if !batch.courses.is_empty() {
            history::mark_missing(&tx, batch, &seen, now)?;
            tx.execute(
                "UPDATE settings SET value=? WHERE key='course-recording:pta'",
                [settings.value.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(total)
    }
}

impl Repository {
    pub fn linked_ids(&self) -> Result<std::collections::HashSet<String>> {
        let mut q = self
            .0
            .prepare("SELECT id FROM tasks WHERE protected_link IS NOT NULL")?;
        Ok(q.query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
}
