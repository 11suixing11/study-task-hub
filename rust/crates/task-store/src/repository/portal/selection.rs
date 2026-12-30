use super::super::{Courses, Repository, Selection, StoreError, reconcile};
use super::PORTALS;
use crate::decode_task;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use study_task_domain::Source;

struct Config {
    value: Value,
    selection: Selection,
    names: BTreeMap<String, String>,
}

fn validate(keys: &BTreeSet<String>) -> Result<(), StoreError> {
    if keys
        .iter()
        .any(|key| key.len() != 64 || !key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
    {
        return Err(StoreError::InvalidData);
    }
    Ok(())
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.contains("//")
        && !name.chars().any(char::is_control)
        && name.encode_utf16().nth(200).is_none()
}

fn config(db: &Connection, id: &str) -> Result<Config, StoreError> {
    if !PORTALS.contains(&id) {
        return Err(StoreError::InvalidData);
    }
    let courses = Courses::load(db, id)?;
    let value = courses.value;
    let revision = value
        .get("Revision")
        .map_or(Some(0), Value::as_i64)
        .filter(|r| *r >= 0)
        .ok_or(StoreError::InvalidData)?;
    let mut selection = Selection {
        revision,
        ..Default::default()
    };
    let mut names = BTreeMap::new();
    // Migrated recording preferences and grants for other sites never opt this site in.
    if courses.confirmed && !courses.all && value["PreviewPortalV1"].as_str() == Some(id) {
        selection.keys = serde_json::from_value(value["PreviewClasses"].clone())
            .map_err(|_| StoreError::InvalidData)?;
        validate(&selection.keys)?;
        selection.automatic =
            value["PreviewAuto"].as_bool() == Some(true) && !selection.keys.is_empty();
        let labels = value["PreviewNames"]
            .as_object()
            .ok_or(StoreError::InvalidData)?;
        for key in &selection.keys {
            if let Some(name) = labels
                .get(key)
                .and_then(Value::as_str)
                .filter(|s| valid_name(s))
            {
                names.insert(key.clone(), name.to_owned());
            }
        }
    }
    Ok(Config {
        value,
        selection,
        names,
    })
}

pub(super) fn load(db: &Connection, id: &str) -> Result<Selection, StoreError> {
    Ok(config(db, id)?.selection)
}

impl Repository {
    pub fn portal_selection(&self, id: &str) -> Result<Selection, StoreError> {
        load(&self.0, id)
    }

    pub fn portal_names(&self, id: &str) -> Result<BTreeMap<String, String>, StoreError> {
        Ok(config(&self.0, id)?.names)
    }

    pub fn select_portal(
        &mut self,
        id: &str,
        sel: &Selection,
        names: &BTreeMap<String, String>,
        now: DateTime<Utc>,
    ) -> Result<Selection, StoreError> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut saved = config(&tx, id)?;
        if saved.selection.revision != sel.revision {
            return Err(StoreError::Conflict);
        }
        validate(&sel.keys)?;
        let revision = sel.revision.checked_add(1).ok_or(StoreError::InvalidData)?;
        let automatic = sel.automatic && !sel.keys.is_empty();
        saved.names.retain(|key, _| sel.keys.contains(key));
        // A partial catalog can omit a previously selected course.
        for key in &sel.keys {
            if let Some(name) = names.get(key).filter(|s| valid_name(s)) {
                saved.names.insert(key.clone(), name.trim().to_owned());
            }
        }

        // Courses uses qualified keys even before the first task arrives.
        // Only raw portal keys can be part of the sync grant.
        let prefix = format!("{id}:");
        let mut recorded: BTreeSet<_> = sel
            .keys
            .iter()
            .map(|key| format!("{prefix}{key}"))
            .collect();
        {
            let mut stmt = tx.prepare(
                "SELECT id,revision,source_key,payload FROM tasks
                 WHERE json_extract(payload,'$.PlatformId')=?1",
            )?;
            for row in stmt.query_map([id], decode_task)? {
                let task = row?.ok_or(StoreError::InvalidData)?;
                let keep = if task.source == Source::Manual {
                    recorded.insert(task.course_key());
                    true
                } else {
                    // A name-derived fallback could also match an unselected course.
                    let key = task
                        .recording_course_key
                        .strip_prefix(&prefix)
                        .unwrap_or(&task.recording_course_key);
                    sel.keys.contains(key)
                };
                reconcile(&tx, &task, now, keep)?;
            }
        }
        saved.value["SelectionConfirmed"] = json!(true);
        saved.value["RecordAllCourses"] = json!(false);
        saved.value["HideUnselectedTasks"] = json!(false);
        saved.value["SelectedCourseKeys"] = json!(recorded);
        saved.value["PreviewPortalV1"] = json!(id);
        saved.value["PreviewClasses"] = json!(sel.keys);
        saved.value["PreviewAuto"] = json!(automatic);
        saved.value["PreviewNames"] = json!(saved.names);
        saved.value["Revision"] = json!(revision);
        tx.execute(
            "INSERT OR REPLACE INTO settings(key,value) VALUES(?1,?2)",
            params![format!("course-recording:{id}"), saved.value.to_string()],
        )?;
        tx.commit()?;
        Ok(Selection {
            revision,
            keys: sel.keys.clone(),
            automatic,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeMap, PORTALS, Repository, Selection, Source, StoreError, Utc, json, params};
    use chrono::TimeDelta;
    use study_task_domain::{DeadlineKind, Draft, Evidence, Task};

    #[test]
    fn migrated_preferences_and_other_sites_cannot_grant_sync() {
        let mut repo = Repository::open(":memory:").unwrap();
        let key = "a".repeat(64);
        let legacy = json!({
            "SelectionConfirmed": true, "Revision": 7, "SelectedCourseKeys": [key],
            "PreviewPta": true, "PreviewAuto": true, "PreviewClasses": [key],
            "PreviewPortalV1": "changjiang", "PreviewNames": { (key.clone()): "旧名称" }
        });
        repo.0
            .execute(
                "INSERT INTO settings VALUES('course-recording:yuketang',?)",
                [legacy.to_string()],
            )
            .unwrap();
        for &id in PORTALS {
            let mut sel = repo.portal_selection(id).unwrap();
            assert_eq!(sel.revision, if id == "yuketang" { 7 } else { 0 });
            assert!(sel.keys.is_empty() && !sel.automatic);
            assert!(repo.portal_names(id).unwrap().is_empty());
            sel.keys.insert(key.clone());
            sel.automatic = id == "yuketang";
            let names = BTreeMap::from([(key.clone(), id.to_owned())]);
            let saved = repo.select_portal(id, &sel, &names, Utc::now()).unwrap();
            assert_eq!(saved.revision, sel.revision + 1);
            assert!(matches!(
                repo.select_portal(id, &sel, &BTreeMap::new(), Utc::now()),
                Err(StoreError::Conflict)
            ));
        }
        for &id in PORTALS {
            let saved = repo.portal_selection(id).unwrap();
            assert_eq!(saved.automatic, id == "yuketang");
            assert_eq!(saved.keys.len(), 1);
            assert!(saved.keys.contains(&key));
            assert_eq!(repo.portal_names(id).unwrap()[&key], id);
        }
        assert!(matches!(
            repo.portal_selection("pta"),
            Err(StoreError::InvalidData)
        ));
    }

    #[test]
    fn only_selected_labels_survive_a_partial_catalog_and_clearing_disables_auto() {
        let mut repo = Repository::open(":memory:").unwrap();
        let now = Utc::now();
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let names = BTreeMap::from([
            (a.clone(), "保留".into()),
            (b.clone(), "https://example.invalid/course".into()),
            ("c".repeat(64), "未选".into()),
        ]);
        let mut sel = Selection {
            keys: [a.clone(), b.clone()].into(),
            automatic: true,
            ..Default::default()
        };
        sel = repo.select_portal("mooc", &sel, &names, now).unwrap();
        let raw = super::config(&repo.0, "mooc").unwrap().value.to_string();
        assert!(!raw.contains("未选") && !raw.contains("https://"));
        sel.keys.remove(&b);
        sel = repo
            .select_portal("mooc", &sel, &BTreeMap::new(), now)
            .unwrap();
        assert_eq!(repo.portal_names("mooc").unwrap()[&a], "保留");
        sel.keys.clear();
        let cleared = repo.select_portal("mooc", &sel, &names, now).unwrap();
        assert!(!cleared.automatic && cleared.keys.is_empty());
        assert!(repo.portal_selection("mooc").unwrap() == cleared);
        assert!(repo.portal_names("mooc").unwrap().is_empty());
        let stored = super::config(&repo.0, "mooc").unwrap().value;
        assert_eq!(stored["PreviewNames"], json!({}));
    }

    #[test]
    fn invalid_keys_and_overflow_never_write() {
        let mut repo = Repository::open(":memory:").unwrap();
        let mut sel = Selection::default();
        for bad in [
            "A".repeat(64),
            "0".repeat(63),
            "g".repeat(64),
            "课".repeat(22),
        ] {
            sel.keys = [bad].into();
            assert!(matches!(
                repo.select_portal("mooc", &sel, &BTreeMap::new(), Utc::now()),
                Err(StoreError::InvalidData)
            ));
        }
        repo.0
            .execute(
                "INSERT INTO settings VALUES('course-recording:mooc',?)",
                [json!({"Revision": i64::MAX}).to_string()],
            )
            .unwrap();
        let current = repo.portal_selection("mooc").unwrap();
        assert!(matches!(
            repo.select_portal("mooc", &current, &BTreeMap::new(), Utc::now()),
            Err(StoreError::InvalidData)
        ));
        assert_eq!(repo.portal_selection("mooc").unwrap().revision, i64::MAX);
    }

    #[test]
    fn manual_and_same_name_courses_reconcile_atomically() {
        let mut repo = Repository::open(":memory:").unwrap();
        let now = Utc::now();
        let draft = Draft {
            title: "示例任务".into(),
            platform_id: "mooc".into(),
            course_name: "同名课程".into(),
            deadline_kind: DeadlineKind::Known,
            deadline_utc: Some(now + TimeDelta::hours(1)),
            ..Default::default()
        };
        let manual = repo.create(draft.clone(), now).unwrap();
        let add = |key: String| {
            let mut task = Task::manual(draft.clone(), now).unwrap();
            task.source = Source::Mooc;
            task.deadline_evidence = Evidence::PlatformDate;
            task.recording_course_key = key;
            repo.0
                .execute(
                    "INSERT INTO tasks(id,revision,payload) VALUES(?,1,?)",
                    params![task.id, json!(task).to_string()],
                )
                .unwrap();
            task.id
        };
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let first = add(a.clone());
        let second = add(format!("mooc:{b}"));
        let count = |repo: &Repository, id: &str| {
            repo.0
                .query_row(
                    "SELECT count(*) FROM reminders WHERE task_id=?",
                    [id],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap()
        };
        let mut sel = Selection {
            keys: [a].into(),
            automatic: true,
            ..Default::default()
        };
        let names = BTreeMap::new();
        sel = repo.select_portal("mooc", &sel, &names, now).unwrap();
        assert_eq!(count(&repo, &first), 2);
        assert_eq!(count(&repo, &second), 0);
        assert_eq!(repo.portal_selection("mooc").unwrap().keys.len(), 1);
        let stored = super::config(&repo.0, "mooc").unwrap().value;
        let recorded = stored["SelectedCourseKeys"].as_array().unwrap();
        assert_eq!(recorded.len(), 2);
        assert!(recorded.contains(&json!(format!("mooc:{}", "a".repeat(64)))));
        assert!(recorded.contains(&json!(manual.course_key())));
        sel.keys = [b].into();
        sel = repo.select_portal("mooc", &sel, &names, now).unwrap();
        assert_eq!(count(&repo, &first), 0);
        assert_eq!(count(&repo, &second), 2);
        sel.keys.clear();
        repo.0
            .execute_batch(
                "CREATE TRIGGER reject_setting BEFORE INSERT ON settings
                 BEGIN SELECT RAISE(ABORT,'test'); END;",
            )
            .unwrap();
        assert!(repo.select_portal("mooc", &sel, &names, now).is_err());
        assert_eq!(count(&repo, &second), 2);
        assert!(repo.portal_selection("mooc").unwrap().automatic);
        repo.0.execute_batch("DROP TRIGGER reject_setting").unwrap();
        let cleared = repo.select_portal("mooc", &sel, &names, now).unwrap();
        assert!(cleared.keys.is_empty() && !cleared.automatic);
        assert_eq!(count(&repo, &second), 0);
        assert_eq!(count(&repo, &manual.id), 2);
        assert!(repo.visible_task(&manual.id).unwrap().is_some());
    }
}
