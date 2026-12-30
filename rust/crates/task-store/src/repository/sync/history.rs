use super::*;

pub(super) fn mark_missing(
    db: &Connection,
    batch: &SyncBatch,
    seen: &BTreeSet<&str>,
    now: DateTime<Utc>,
) -> Result<()> {
    let complete: Vec<_> = batch
        .courses
        .iter()
        .filter(|c| {
            c.membership_complete
                && c.observed == c.rows.len()
                && matches!(c.issue, None | Some(REVIEW))
        })
        .map(|c| &c.key)
        .collect();
    if complete.is_empty() || batch.failed_stage.is_some() {
        return Ok(());
    }

    // Match stable class and source keys, never the editable course name.
    // Scan once for the entire batch and finish reading before updating tasks.
    let mut select = db.prepare(
        "SELECT id,revision,source_key,payload FROM tasks
         WHERE source_key IS NOT NULL AND source_key!=''
           AND source_key NOT IN (SELECT value FROM json_each(?1))
           AND json_extract(payload,'$.RecordingCourseKey') IN (SELECT value FROM json_each(?2))
           AND json_extract(payload,'$.PlatformId')='pta'
           AND json_extract(payload,'$.Source')=?3
           AND json_type(payload,'$.PtaMissing') IS NOT 'true'",
    )?;
    let missing = select
        .query_map(
            params![
                json!(seen).to_string(),
                json!(complete).to_string(),
                Source::Pta as u8
            ],
            decode_task,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if missing.is_empty() {
        return Ok(());
    }

    let mut update =
        db.prepare("UPDATE tasks SET revision=?1,payload=?2 WHERE id=?3 AND revision=?4")?;
    let mut ids = Vec::with_capacity(missing.len());
    for previous in missing {
        let previous = previous.ok_or(StoreError::InvalidData)?;
        let mut task = previous.clone();
        let revision = previous.revision;
        task.revision = revision.checked_add(1).ok_or(StoreError::InvalidData)?;
        task.updated_at_utc = now;
        task.metadata.insert("PtaMissing".into(), json!(true));
        if update.execute(params![task.revision, encode(&task)?, task.id, revision])? != 1 {
            return Err(StoreError::Conflict);
        }
        timeline::record(db, Some(&previous), &task, EventOrigin::Sync)?;
        ids.push(task.id);
    }
    // Cancel all unsent kinds and leases together, keeping delivery history.
    db.execute(
        "DELETE FROM reminders WHERE state!='requested'
         AND task_id IN (SELECT value FROM json_each(?1))",
        [json!(ids).to_string()],
    )?;
    Ok(())
}
