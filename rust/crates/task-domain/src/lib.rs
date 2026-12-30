//! Shared task rules. JSON names and numeric discriminants match TaskDomain.cs.
mod filter;
mod reminder;
pub use filter::*;
pub use reminder::*;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_repr::{Deserialize_repr, Serialize_repr};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize_repr, Deserialize_repr)]
#[repr(u8)]
pub enum State {
    #[default]
    Pending,
    Completed,
    Ignored,
    Returned,
    NeedsReview,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize_repr, Deserialize_repr)]
#[repr(u8)]
pub enum Source {
    #[default]
    Manual,
    Chaoxing,
    RainClassroom,
    Mooc,
    Xuetang,
    Ucampus,
    Fif,
    Zhihuishu,
    Pta,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize_repr, Deserialize_repr)]
#[repr(u8)]
pub enum DeadlineKind {
    #[default]
    Unknown,
    Known,
    None,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize_repr, Deserialize_repr)]
#[repr(u8)]
pub enum Evidence {
    #[default]
    Unknown,
    PlatformDate,
    InferredYear,
    RemainingTime,
}

pub mod overrides {
    pub const TITLE: u32 = 1;
    pub const COURSE: u32 = 2;
    pub const DEADLINE: u32 = 4;
    pub const LINK: u32 = 8;
    pub const PROGRESS: u32 = 16;
    pub const PRIORITY: u32 = 32;
    pub const BEGIN: u32 = 64;
    pub const STATE: u32 = 128;
    pub const SCORE: u32 = 256;
}

pub const PLATFORMS: &[(&str, &str)] = &[
    ("chaoxing", "学习通"),
    ("mooc", "中国大学 MOOC"),
    ("changjiang", "长江雨课堂"),
    ("yuketang", "雨课堂"),
    ("ucampus", "U 校园"),
    ("fif", "Fi 口语"),
    ("xuetang", "学堂在线"),
    ("zhihuishu", "智慧树"),
    ("pta", "PTA"),
    ("uai", "U 校园 AI 版"),
];

pub fn platform_name(id: &str) -> &str {
    PLATFORMS.iter().find(|p| p.0 == id).map_or(id, |p| p.1)
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct Task {
    pub id: String,
    pub revision: i32,
    pub source: Source,
    pub source_key: Option<String>,
    pub title: String,
    pub platform_id: String,
    #[serde(default)]
    pub course_name: String,
    #[serde(default)]
    pub recording_course_key: String,
    pub state: State,
    #[serde(default)]
    pub deadline_kind: DeadlineKind,
    pub begin_utc: Option<DateTime<Utc>>,
    pub deadline_utc: Option<DateTime<Utc>>,
    #[serde(default)]
    pub deadline_evidence: Evidence,
    pub progress_percent: Option<f64>,
    #[serde(default)]
    pub score_text: String,
    #[serde(default)]
    pub notes: String,
    pub priority_override: Option<u8>,
    #[serde(default)]
    pub platform_state_evidence: String,
    pub platform_observed_state: Option<State>,
    pub platform_state_observed_at_utc: Option<DateTime<Utc>>,
    #[serde(default)]
    pub platform_attention_token: String,
    #[serde(default)]
    pub platform_attention_acknowledged_token: String,
    pub created_at_utc: DateTime<Utc>,
    pub updated_at_utc: DateTime<Utc>,
    #[serde(default)]
    pub overrides: u32,
    // Includes original platform text, detail evidence and future extension fields.
    #[serde(flatten)]
    pub metadata: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Default)]
pub struct Draft {
    pub title: String,
    pub platform_id: String,
    pub course_name: String,
    pub deadline_kind: DeadlineKind,
    pub begin_utc: Option<DateTime<Utc>>,
    pub deadline_utc: Option<DateTime<Utc>>,
    pub confirm_deadline: bool,
    pub progress_percent: Option<f64>,
    pub score_text: String,
    pub notes: String,
    pub priority_override: Option<u8>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    #[error("任务名称、平台、优先级或字段长度无效")]
    InvalidDraft,
    #[error("请核对开放时间和截止时间")]
    InvalidTime,
    #[error("采集任务不能更换平台")]
    PlatformChanged,
    #[error("请核对进度，平台任务须达到 100% 才可手动完成")]
    Progress,
    #[error("只有已完成任务可以标记为被打回")]
    Return,
}

impl Draft {
    fn validate(&self) -> Result<(), RuleError> {
        if self.title.trim().is_empty()
            || self.title.trim().encode_utf16().count() > 300
            || !PLATFORMS.iter().any(|p| p.0 == self.platform_id)
            || self.course_name.encode_utf16().count() > 200
            || self.score_text.encode_utf16().count() > 200
            || self.notes.encode_utf16().count() > 4000
            || self
                .priority_override
                .is_some_and(|p| !(1..=4).contains(&p))
        {
            return Err(RuleError::InvalidDraft);
        }
        if self
            .progress_percent
            .is_some_and(|p| !(0.0..=100.0).contains(&p))
        {
            return Err(RuleError::Progress);
        }
        if (self.deadline_kind == DeadlineKind::Known) != self.deadline_utc.is_some()
            || self
                .begin_utc
                .zip(self.deadline_utc)
                .is_some_and(|(b, d)| b > d)
            || self.deadline_utc.is_some_and(|d| {
                !(-62135510400000..253402214400000).contains(&d.timestamp_millis())
            })
        {
            return Err(RuleError::InvalidTime);
        }
        Ok(())
    }
}

impl From<&Task> for Draft {
    fn from(t: &Task) -> Self {
        Self {
            title: t.title.clone(),
            platform_id: t.platform_id.clone(),
            course_name: t.course_name.clone(),
            deadline_kind: t.deadline_kind,
            begin_utc: t.begin_utc,
            deadline_utc: t.deadline_utc,
            confirm_deadline: false,
            progress_percent: t.progress_percent,
            score_text: t.score_text.clone(),
            notes: t.notes.clone(),
            priority_override: t.priority_override,
        }
    }
}

impl Task {
    pub fn manual(draft: Draft, now: DateTime<Utc>) -> Result<Self, RuleError> {
        draft.validate()?;
        Ok(Self {
            id: Uuid::new_v4().simple().to_string(),
            revision: 1,
            source: Source::Manual,
            source_key: None,
            title: draft.title.trim().into(),
            platform_id: draft.platform_id,
            course_name: draft.course_name.trim().into(),
            recording_course_key: String::new(),
            state: State::Pending,
            deadline_kind: draft.deadline_kind,
            begin_utc: draft.begin_utc,
            deadline_utc: draft.deadline_utc,
            deadline_evidence: Evidence::Unknown,
            progress_percent: draft.progress_percent,
            score_text: draft.score_text.trim().into(),
            notes: draft.notes.trim().into(),
            priority_override: draft.priority_override,
            platform_state_evidence: String::new(),
            platform_observed_state: None,
            platform_state_observed_at_utc: None,
            platform_attention_token: String::new(),
            platform_attention_acknowledged_token: String::new(),
            created_at_utc: now,
            updated_at_utc: now,
            overrides: 0,
            metadata: BTreeMap::new(),
        })
    }

    pub fn edit(&mut self, draft: Draft) -> Result<(), RuleError> {
        use overrides::*;
        draft.validate()?;
        if self.source != Source::Manual {
            if draft.platform_id != self.platform_id {
                return Err(RuleError::PlatformChanged);
            }
            if self.state == State::Completed
                && self.platform_state_evidence != "explicit"
                && draft.progress_percent.is_some_and(|p| p != 100.0)
            {
                return Err(RuleError::Progress);
            }
            for (changed, flag) in [
                (self.title != draft.title.trim(), TITLE),
                (self.course_name != draft.course_name.trim(), COURSE),
                (
                    draft.confirm_deadline
                        || self.deadline_kind != draft.deadline_kind
                        || self.deadline_utc != draft.deadline_utc,
                    DEADLINE,
                ),
                (self.begin_utc != draft.begin_utc, BEGIN),
                (self.progress_percent != draft.progress_percent, PROGRESS),
                (self.priority_override != draft.priority_override, PRIORITY),
                (self.score_text != draft.score_text.trim(), SCORE),
            ] {
                if changed {
                    self.overrides |= flag;
                }
            }
        }
        self.title = draft.title.trim().into();
        self.course_name = draft.course_name.trim().into();
        self.platform_id = draft.platform_id;
        self.begin_utc = draft.begin_utc;
        self.deadline_utc = draft.deadline_utc;
        self.deadline_kind = draft.deadline_kind;
        self.progress_percent = draft.progress_percent;
        self.priority_override = draft.priority_override;
        self.notes = draft.notes.trim().into();
        self.score_text = draft.score_text.trim().into();
        Ok(())
    }

    pub fn set_state(&mut self, next: State) -> Result<(), RuleError> {
        if self.state != next {
            if next == State::Returned && self.state != State::Completed {
                return Err(RuleError::Return);
            }
            if next == State::Completed
                && self.source != Source::Manual
                && self.progress_percent.is_some_and(|p| p != 100.0)
            {
                return Err(RuleError::Progress);
            }
        }
        self.state = next;
        if self.source != Source::Manual {
            self.overrides |= overrides::STATE;
        }
        self.acknowledge();
        Ok(())
    }

    pub fn acknowledge(&mut self) {
        self.platform_attention_acknowledged_token
            .clone_from(&self.platform_attention_token);
    }

    fn manual_closure(&self) -> bool {
        self.source != Source::Manual
            && self.overrides & overrides::STATE != 0
            && matches!(self.state, State::Completed | State::Ignored)
    }

    fn metadata_flag(&self, key: &str) -> bool {
        self.metadata.get(key).and_then(serde_json::Value::as_bool) == Some(true)
    }

    /// A PTA list observation, independent of the saved state and deadline evidence.
    pub fn missing_from_platform(&self) -> bool {
        self.source == Source::Pta && self.metadata_flag("PtaMissing")
    }

    pub fn attention(&self) -> bool {
        self.manual_closure()
            && !self.missing_from_platform()
            && matches!(
                self.platform_observed_state,
                Some(State::Pending | State::Returned)
            )
            && !self.platform_attention_token.is_empty()
            && self.platform_attention_token != self.platform_attention_acknowledged_token
    }

    /// A retained date or manual state can coexist with an ambiguous platform observation.
    pub fn needs_verification(&self) -> bool {
        !self.missing_from_platform() && self.metadata_flag("NeedsVerification")
    }

    pub fn active(&self) -> bool {
        if self.missing_from_platform() {
            return false;
        }
        matches!(
            self.state,
            State::Pending | State::Returned | State::NeedsReview
        ) || self.attention()
    }

    pub fn observe(&mut self, observed: Option<State>, evidence: &str, now: DateTime<Utc>) {
        let Some(state) = observed else { return };
        if self.source == Source::Manual
            || state == State::NeedsReview
            || (state == State::Pending
                && self.source != Source::Chaoxing
                && !matches!(evidence, "explicit" | "platform_progress"))
        {
            return;
        }
        let ongoing = matches!(
            self.platform_observed_state,
            Some(State::Pending | State::Returned)
        ) && !self.platform_attention_token.is_empty();
        let conflict = self.manual_closure()
            && (state == State::Returned
                || state == State::Pending
                    && (self.platform_observed_state == Some(State::Completed) || ongoing));
        if !conflict || !ongoing {
            self.platform_attention_token = if conflict {
                Uuid::new_v4().simple().to_string()
            } else {
                String::new()
            };
            self.platform_attention_acknowledged_token.clear();
        }
        if self.overrides & overrides::STATE == 0 {
            self.state = state;
        }
        self.platform_observed_state = Some(state);
        self.platform_state_observed_at_utc = Some(now);
        self.platform_state_evidence = evidence.into();
    }

    pub fn trusted_deadline(&self) -> Option<DateTime<Utc>> {
        self.deadline_utc.filter(|_| {
            self.deadline_kind == DeadlineKind::Known
                && (self.source == Source::Manual
                    || self.overrides & overrides::DEADLINE != 0
                    || self.deadline_evidence == Evidence::PlatformDate)
        })
    }
    pub fn usable_deadline(&self) -> Option<DateTime<Utc>> {
        self.trusted_deadline().or_else(|| {
            self.deadline_utc.filter(|_| {
                self.deadline_kind == DeadlineKind::Known
                    && matches!(
                        self.deadline_evidence,
                        Evidence::InferredYear | Evidence::RemainingTime
                    )
            })
        })
    }
    pub fn priority(&self, now: DateTime<Utc>) -> u8 {
        if self.missing_from_platform() {
            return 4;
        }
        if self.deadline_kind == DeadlineKind::None
            && (self.source == Source::Manual || self.overrides & overrides::DEADLINE != 0)
        {
            return self.priority_override.unwrap_or(3);
        }
        let Some(deadline) = self.usable_deadline() else {
            return self.priority_override.unwrap_or(4);
        };
        let delta = deadline - now;
        if delta <= TimeDelta::zero() {
            return 0;
        }
        self.priority_override
            .unwrap_or(if delta <= TimeDelta::hours(2) {
                1
            } else if delta <= TimeDelta::hours(24) {
                2
            } else {
                3
            })
    }
}

fn hash(value: &str) -> String {
    format!("{:X}", Sha256::digest(value.as_bytes()))
}
