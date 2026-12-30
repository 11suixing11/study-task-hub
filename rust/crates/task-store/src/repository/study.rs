use super::{Repository, Result, StoreError, load_task};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use study_task_domain::Task;

const MAX_BANK_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StudyProgress {
    pub total: u32,
    pub filled: u32,
    pub sent: bool,
    pub confirmed: bool,
    pub position: u32,
    pub duration: u32,
    pub chapters: u32,
    /// Unix seconds.
    pub updated_at: i64,
}

impl StudyProgress {
    fn validate(&self) -> Result<()> {
        if self.filled > self.total
            || (self.confirmed && !self.sent)
            || (self.sent && (self.total == 0 || self.filled != self.total))
            || self.position > self.duration
            || !(0..=253_402_300_799).contains(&self.updated_at)
        {
            return Err(StoreError::InvalidData);
        }
        Ok(())
    }
}

fn check_task(db: &Connection, t: &Task) -> Result<()> {
    if load_task(db, &t.id, t.revision)? != *t {
        return Err(StoreError::Conflict);
    }
    Ok(())
}

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |row| row.get(0),
    )?)
}

fn check_bank(sealed: &[u8]) -> Result<()> {
    if sealed.is_empty() || sealed.len() > MAX_BANK_BYTES {
        return Err(StoreError::InvalidData);
    }
    Ok(())
}

impl Repository {
    pub fn study_progress(&self, t: &Task) -> Result<Option<StudyProgress>> {
        let tx = self.0.unchecked_transaction()?;
        check_task(&tx, t)?;
        if !has_table(&tx, "study_progress")? {
            return Ok(None);
        }
        let progress = tx
            .query_row(
                "SELECT total,filled,sent,confirmed,position,duration,chapters,updated_at
                 FROM study_progress WHERE task_id=?1",
                [&t.id],
                |row| {
                    Ok(StudyProgress {
                        total: row.get(0)?,
                        filled: row.get(1)?,
                        sent: row.get(2)?,
                        confirmed: row.get(3)?,
                        position: row.get(4)?,
                        duration: row.get(5)?,
                        chapters: row.get(6)?,
                        updated_at: row.get(7)?,
                    })
                },
            )
            .optional()?;
        if let Some(v) = &progress {
            v.validate()?;
        }
        Ok(progress)
    }

    pub fn save_study_progress(&mut self, t: &Task, v: &StudyProgress) -> Result<()> {
        v.validate()?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_task(&tx, t)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS study_progress (
                task_id TEXT PRIMARY KEY NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
                total INTEGER NOT NULL,
                filled INTEGER NOT NULL,
                sent INTEGER NOT NULL CHECK(sent IN (0,1)),
                confirmed INTEGER NOT NULL CHECK(confirmed IN (0,1)),
                position INTEGER NOT NULL,
                duration INTEGER NOT NULL,
                chapters INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            ) WITHOUT ROWID;",
        )?;
        // Sending and receiving confirmation can happen in the same second.
        let changed = tx.execute(
            "INSERT INTO study_progress
                (task_id,total,filled,sent,confirmed,position,duration,chapters,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(task_id) DO UPDATE SET
                total=excluded.total,filled=excluded.filled,sent=excluded.sent,
                confirmed=excluded.confirmed,position=excluded.position,
                duration=excluded.duration,chapters=excluded.chapters,updated_at=excluded.updated_at
             WHERE excluded.updated_at >= study_progress.updated_at",
            params![
                t.id,
                v.total,
                v.filled,
                v.sent,
                v.confirmed,
                v.position,
                v.duration,
                v.chapters,
                v.updated_at
            ],
        )?;
        if changed != 1 {
            return Err(StoreError::Conflict);
        }
        tx.commit()?;
        Ok(())
    }

    /// Model settings are separate from the bank. An old preview DB stays intact on read.
    pub fn study_model(&self) -> Result<Option<Vec<u8>>> {
        if !has_table(&self.0, "study_model")? {
            return Ok(None);
        }
        self.0
            .query_row("SELECT sealed FROM study_model WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(Into::into)
    }

    pub fn set_study_model(&mut self, sealed: Option<&[u8]>) -> Result<()> {
        if sealed.is_some_and(|bytes| bytes.is_empty() || bytes.len() > 65536) {
            return Err(StoreError::InvalidData);
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS study_model (
            id INTEGER PRIMARY KEY CHECK(id=1),
            sealed BLOB NOT NULL CHECK(length(sealed) BETWEEN 1 AND 65536)
        );",
        )?;
        if let Some(bytes) = sealed {
            tx.execute(
                "INSERT INTO study_model(id,sealed) VALUES(1,?1)
                ON CONFLICT(id) DO UPDATE SET sealed=excluded.sealed",
                [bytes],
            )?;
        } else {
            tx.execute("DELETE FROM study_model", [])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn study_bank(&self) -> Result<Option<Vec<u8>>> {
        if !has_table(&self.0, "study_bank")? {
            return Ok(None);
        }
        let mut stmt = self.0.prepare("SELECT sealed FROM study_bank WHERE id=1")?;
        let mut rows = stmt.query([])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let sealed = row
            .get_ref(0)?
            .as_blob()
            .map_err(|_| StoreError::InvalidData)?;
        check_bank(sealed)?;
        Ok(Some(sealed.to_vec()))
    }

    /// The caller supplies locally protected bytes. None clears the single entry.
    pub fn set_study_bank(&mut self, sealed: Option<&[u8]>) -> Result<()> {
        if let Some(bytes) = sealed {
            check_bank(bytes)?;
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS study_bank (
                id INTEGER PRIMARY KEY CHECK(id=1),
                sealed BLOB NOT NULL
            );",
        )?;
        if let Some(bytes) = sealed {
            tx.execute(
                "INSERT INTO study_bank(id,sealed) VALUES(1,?1)
                 ON CONFLICT(id) DO UPDATE SET sealed=excluded.sealed",
                [bytes],
            )?;
        } else {
            tx.execute("DELETE FROM study_bank", [])?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Change;
    use chrono::Utc;
    use study_task_domain::Draft;

    fn task(repo: &mut Repository) -> Result<Task> {
        repo.create(
            Draft {
                title: "合成任务".into(),
                platform_id: "mooc".into(),
                progress_percent: Some(25.0),
                ..Draft::default()
            },
            Utc::now(),
        )
    }

    #[test]
    fn v1_reads_are_lazy_and_progress_follows_task_id() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        let mut repo = Repository::open(&path)?;
        let a = task(&mut repo)?;
        let b = task(&mut repo)?;
        assert_eq!(repo.study_progress(&a)?, None);
        assert!(repo.study_bank()?.is_none());
        assert!(!has_table(&repo.0, "study_progress")?);
        assert!(!has_table(&repo.0, "study_bank")?);

        let media = StudyProgress {
            position: 13,
            duration: 60,
            chapters: 2,
            updated_at: 1_800_000_000,
            ..StudyProgress::default()
        };
        let exercise = StudyProgress {
            total: 5,
            filled: 3,
            updated_at: media.updated_at,
            ..StudyProgress::default()
        };
        repo.save_study_progress(&a, &media)?;
        assert_eq!(repo.study_progress(&b)?, None);
        repo.save_study_progress(&b, &exercise)?;
        assert!(!has_table(&repo.0, "study_bank")?);
        drop(repo);

        let mut repo = Repository::open(&path)?;
        assert!(repo.visible_task(&a.id)?.as_ref() == Some(&a));
        assert!(repo.visible_task(&b.id)?.as_ref() == Some(&b));
        assert_eq!(repo.study_progress(&a)?, Some(media.clone()));
        repo.delete(&a.id, a.revision)?;
        let count: i64 = repo
            .0
            .query_row("SELECT count(*) FROM study_progress", [], |r| r.get(0))?;
        assert_eq!(count, 1);
        assert_eq!(repo.study_progress(&b)?, Some(exercise));
        assert!(matches!(
            repo.save_study_progress(&a, &media),
            Err(StoreError::Conflict)
        ));
        Ok(())
    }

    #[test]
    fn stale_snapshots_and_older_progress_cannot_overwrite_confirmation() -> Result<()> {
        let mut repo = Repository::open(":memory:")?;
        let t = task(&mut repo)?;
        let mut progress = StudyProgress {
            total: 3,
            filled: 3,
            sent: true,
            updated_at: 100,
            ..StudyProgress::default()
        };
        repo.save_study_progress(&t, &progress)?;
        progress.confirmed = true;
        repo.save_study_progress(&t, &progress)?;
        let mut other = t.clone();
        other.platform_id = "pta".into();
        assert!(matches!(
            repo.save_study_progress(&other, &progress),
            Err(StoreError::Conflict)
        ));
        let current = repo.change(&t.id, t.revision, Change::Acknowledge, Utc::now())?;
        assert!(matches!(repo.study_progress(&t), Err(StoreError::Conflict)));
        assert!(matches!(
            repo.save_study_progress(&t, &progress),
            Err(StoreError::Conflict)
        ));
        let older = StudyProgress {
            updated_at: 99,
            confirmed: false,
            ..progress.clone()
        };
        assert!(matches!(
            repo.save_study_progress(&current, &older),
            Err(StoreError::Conflict)
        ));
        assert_eq!(repo.study_progress(&current)?, Some(progress));
        Ok(())
    }

    #[test]
    fn inconsistent_progress_is_rejected_before_creation() -> Result<()> {
        let mut repo = Repository::open(":memory:")?;
        let t = task(&mut repo)?;
        let valid = StudyProgress {
            total: 2,
            filled: 2,
            position: 5,
            duration: 8,
            updated_at: 100,
            ..StudyProgress::default()
        };
        for (total, filled, sent, confirmed) in [
            (1, 2, false, false),
            (2, 2, false, true),
            (2, 1, true, false),
            (0, 0, true, false),
        ] {
            let invalid = StudyProgress {
                total,
                filled,
                sent,
                confirmed,
                ..valid.clone()
            };
            assert!(matches!(
                repo.save_study_progress(&t, &invalid),
                Err(StoreError::InvalidData)
            ));
        }
        assert!(!has_table(&repo.0, "study_progress")?);
        let mut invalid = valid.clone();
        invalid.position = 9;
        assert!(invalid.validate().is_err());
        invalid.position = 5;
        invalid.updated_at = -1;
        assert!(invalid.validate().is_err());
        invalid.updated_at = 1_800_000_000_000;
        assert!(invalid.validate().is_err());

        repo.save_study_progress(&t, &valid)?;
        repo.0.execute("UPDATE study_progress SET filled=3", [])?;
        assert!(matches!(
            repo.study_progress(&t),
            Err(StoreError::InvalidData)
        ));
        Ok(())
    }

    #[test]
    fn sealed_bank_is_bounded_replaceable_and_clearable_across_reopens() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bank.db");
        let mut repo = Repository::open(&path)?;
        let bytes = vec![0xa5; MAX_BANK_BYTES + 1];
        repo.set_study_bank(Some(&bytes[..MAX_BANK_BYTES]))?;
        assert!(repo.study_bank()?.as_deref() == Some(&bytes[..MAX_BANK_BYTES]));
        let sample = [0, 0xff, 1];
        repo.set_study_bank(Some(&sample))?;
        for invalid in [&bytes[..0], &bytes[..]] {
            assert!(matches!(
                repo.set_study_bank(Some(invalid)),
                Err(StoreError::InvalidData)
            ));
        }
        assert!(!has_table(&repo.0, "study_progress")?);
        drop(repo);

        let mut repo = Repository::open(&path)?;
        assert!(repo.study_bank()?.as_deref() == Some(sample.as_slice()));
        repo.set_study_bank(None)?;
        drop(repo);
        assert!(Repository::open(&path)?.study_bank()?.is_none());
        Ok(())
    }
}
