use super::*;
use study_task_domain::{DeadlineKind, overrides::*};

pub(in crate::repository) fn merge(mut old: Task, t: &Task, now: DateTime<Utc>) -> Result<Task> {
    let expected = if t.platform_id == "pta" {
        Some(Source::Pta)
    } else {
        crate::portal_source(&t.platform_id)
    };
    if expected != Some(t.source)
        || old.source != t.source
        || old.platform_id != t.platform_id
        || old.source_key != t.source_key
        || old.course_key() != t.course_key()
    {
        return Err(StoreError::Conflict);
    }
    let flags = old.overrides;
    if flags & TITLE == 0 {
        old.title.clone_from(&t.title);
    }
    if flags & COURSE == 0 {
        old.course_name.clone_from(&t.course_name);
    }

    old.metadata.extend(t.metadata.clone());
    let conflict = merge_window(&mut old, t);
    let unknown_state = matches!(t.platform_observed_state, None | Some(State::NeedsReview));
    if unknown_state {
        // Keep the last explicit observation and its attention/acknowledgement pair.
        if flags & STATE == 0 {
            old.state = State::NeedsReview;
        }
    } else {
        old.observe(t.platform_observed_state, "explicit", now);
    }
    let review = conflict
        || unknown_state
        || t.deadline_kind == DeadlineKind::Unknown
        || t.needs_verification();
    old.metadata
        .insert("NeedsVerification".into(), json!(review));
    old.revision = old.revision.checked_add(1).ok_or(StoreError::InvalidData)?;
    old.updated_at_utc = now;
    Ok(old)
}

// A platform value can be explicit but incompatible with a manual endpoint.
// Report that conflict separately from an unknown platform time or status.
fn merge_window(old: &mut Task, t: &Task) -> bool {
    let manual_begin = old.overrides & BEGIN != 0;
    let manual_deadline = old.overrides & DEADLINE != 0;
    if !manual_begin && t.begin_utc.is_some() {
        if manual_deadline
            && t.begin_utc
                .zip(old.deadline_utc)
                .is_some_and(|(b, d)| b > d)
        {
            return true;
        }
        old.begin_utc = t.begin_utc;
    }
    if manual_deadline {
        return false;
    }
    if t.deadline_kind == DeadlineKind::Unknown {
        crate::retire_pta_deadline(old);
        return false;
    }
    if old
        .begin_utc
        .zip(t.deadline_utc)
        .is_some_and(|(b, d)| b > d)
    {
        if manual_begin || t.begin_utc.is_some() {
            crate::retire_pta_deadline(old);
            return true;
        }
        // Only a retained, automatic start conflicts with the new deadline.
        old.begin_utc = None;
    }
    old.deadline_kind = t.deadline_kind;
    old.deadline_utc = t.deadline_utc;
    old.deadline_evidence = t.deadline_evidence;
    false
}
