use super::{Address, Protect, Result, official, read_link};
use chrono::{DateTime, Utc};
use study_task_domain::{Draft, Task};
use study_task_store::{Change, LinkEdit, Repository, StoreError};

const MAX_SAVE_ATTEMPTS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Conflicts {
    Report,
    UseDraft,
}

pub fn save(
    repo: &mut Repository,
    protect: &impl Protect,
    original: Option<&Task>,
    draft: Draft,
    address: Address<'_>,
    now: DateTime<Utc>,
) -> Result<Task> {
    Conflicts::Report.save(repo, protect, original, draft, address, now)
}

/// 用户确认覆盖冲突后，仍以打开编辑器时的任务为基准，只应用本地改动。
pub fn save_resolved(
    repo: &mut Repository,
    protect: &impl Protect,
    original: Option<&Task>,
    draft: Draft,
    address: Address<'_>,
    now: DateTime<Utc>,
) -> Result<Task> {
    Conflicts::UseDraft.save(repo, protect, original, draft, address, now)
}

fn link_edit(
    repo: &Repository,
    protect: &impl Protect,
    original: Option<&Task>,
    platform: &str,
    address: &Address<'_>,
) -> Result<LinkEdit> {
    match address {
        Address::Keep => {
            if let Some(t) = original.filter(|t| t.platform_id != platform) {
                if let Some(link) = read_link(repo, protect, t)? {
                    official(platform, &link)?;
                }
            }
            Ok(LinkEdit::Keep)
        }
        Address::Set(s) if s.trim().is_empty() => Ok(LinkEdit::Remove),
        Address::Set(s) => {
            official(platform, s.trim())?;
            Ok(LinkEdit::Replace(protect.seal(s.trim())?))
        }
    }
}

fn latest_task(repo: &Repository, base: &Task) -> Result<Task> {
    // 即使版本号相同，也不能把已删除任务的草稿写入复用了 ID 的新任务。
    repo.visible_task(&base.id)?
        .filter(|t| {
            t.id == base.id
                && t.revision >= base.revision
                && t.created_at_utc == base.created_at_utc
                && t.platform_id == base.platform_id
                && t.source == base.source
                && t.source_key == base.source_key
                && t.recording_course_key == base.recording_course_key
        })
        .ok_or(StoreError::Conflict)
}

impl Conflicts {
    fn save(
        mut self,
        repo: &mut Repository,
        protect: &impl Protect,
        original: Option<&Task>,
        draft: Draft,
        address: Address<'_>,
        now: DateTime<Utc>,
    ) -> Result<Task> {
        let Some(base) = original else {
            let link = match link_edit(repo, protect, None, &draft.platform_id, &address)? {
                LinkEdit::Replace(bytes) => Some(bytes),
                _ => None,
            };
            return repo.create_with_link(draft, link, now);
        };

        // 读取和写入之间可能又有同步。每轮都从原草稿重算，避免把上一轮同步当成本地编辑。
        for _ in 0..MAX_SAVE_ATTEMPTS {
            let latest = latest_task(repo, base)?;
            let merged = if latest.revision == base.revision {
                draft.clone()
            } else {
                if draft.platform_id != base.platform_id {
                    return Err(StoreError::Conflict);
                }
                // Task 不含链接快照，无法证明新版本的链接没有变化。清空也需要确认。
                if matches!(address, Address::Set(_)) && self == Self::Report {
                    return Err(StoreError::EditConflict);
                }
                self.rebase(base, &draft, &latest)?
            };
            let link = link_edit(repo, protect, Some(&latest), &merged.platform_id, &address)?;
            match repo.change_with_link(
                &latest.id,
                latest.revision,
                Change::Edit(merged),
                link,
                now,
            ) {
                // 确认只适用于这次写入，重试时重新检查后续冲突。
                Err(StoreError::Conflict) => self = Self::Report,
                result => return result,
            }
        }
        Err(StoreError::Conflict)
    }

    fn edited<T: PartialEq>(self, base: T, local: T, latest: T) -> Result<T> {
        if self == Self::Report && latest != base && latest != local {
            return Err(StoreError::EditConflict);
        }
        Ok(local)
    }

    fn field<T: PartialEq>(self, base: T, local: T, latest: T) -> Result<T> {
        if local == base {
            Ok(latest)
        } else {
            self.edited(base, local, latest)
        }
    }

    fn text(self, base: &str, local: &str, latest: &str) -> Result<String> {
        // 与 Task::edit 的规范化保持一致，避免首尾空白触发覆盖。
        self.field(base.trim(), local.trim(), latest.trim())
            .map(str::to_owned)
    }

    fn rebase(self, base: &Task, local: &Draft, latest: &Task) -> Result<Draft> {
        let old_date = (base.deadline_kind, base.deadline_utc);
        let local_date = (local.deadline_kind, local.deadline_utc);
        let new_date = (latest.deadline_kind, latest.deadline_utc);
        // 用原快照识别主动改期。与同步日期相同时，Task::edit 仍需确认标志来保留手动覆盖。
        let confirm_deadline = local.confirm_deadline || local_date != old_date;
        let (deadline_kind, deadline_utc) = if confirm_deadline {
            self.edited(old_date, local_date, new_date)?
        } else {
            new_date
        };
        Ok(Draft {
            platform_id: latest.platform_id.clone(),
            title: self.text(&base.title, &local.title, &latest.title)?,
            course_name: self.text(&base.course_name, &local.course_name, &latest.course_name)?,
            begin_utc: self.field(base.begin_utc, local.begin_utc, latest.begin_utc)?,
            deadline_kind,
            deadline_utc,
            confirm_deadline,
            progress_percent: self.field(
                base.progress_percent,
                local.progress_percent,
                latest.progress_percent,
            )?,
            priority_override: self.field(
                base.priority_override,
                local.priority_override,
                latest.priority_override,
            )?,
            score_text: self.text(&base.score_text, &local.score_text, &latest.score_text)?,
            notes: self.text(&base.notes, &local.notes, &latest.notes)?,
        })
    }
}
