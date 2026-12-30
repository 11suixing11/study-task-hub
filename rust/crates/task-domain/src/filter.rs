use crate::{DeadlineKind, Source, State, Task, hash, platform_name};
use chrono::{DateTime, NaiveDate, TimeDelta, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, fmt::Write};

impl Task {
    pub fn course_key(&self) -> String {
        // Dashboard readers use per-platform hashes in the selection. The global course
        // filter and reminder reconciler always use a platform-qualified key.
        if !matches!(self.source, Source::Manual | Source::Pta | Source::Fif)
            && self.recording_course_key.len() == 64
            && self
                .recording_course_key
                .bytes()
                .all(|c| matches!(c,b'0'..=b'9'|b'a'..=b'f'))
        {
            return format!("{}:{}", self.platform_id, self.recording_course_key);
        }
        if self
            .recording_course_key
            .strip_prefix(&format!("{}:", self.platform_id))
            .is_some_and(|suffix| {
                suffix.len() == 64 && suffix.bytes().all(|c| c.is_ascii_hexdigit())
            })
        {
            return self.recording_course_key.clone();
        }
        let kind = if self.source == Source::Manual {
            "manual"
        } else {
            "legacy"
        };
        // Match System.Text.Json's default escaping before hashing the UTF-8 array.
        let mut identity = format!(r#"["{kind}",""#);
        for unit in self.course_name.trim().encode_utf16() {
            match unit {
                8 => identity.push_str(r"\b"),
                9 => identity.push_str(r"\t"),
                10 => identity.push_str(r"\n"),
                12 => identity.push_str(r"\f"),
                13 => identity.push_str(r"\r"),
                92 => identity.push_str(r"\\"),
                32..=126 if !matches!(unit, 34 | 38 | 39 | 43 | 60 | 62 | 96) => {
                    identity.push(unit as u8 as char)
                }
                _ => write!(identity, r"\u{unit:04X}").unwrap(),
            }
        }
        identity.push_str(r#""]"#);
        format!("{}:{}", self.platform_id, hash(&identity))
    }

    fn matches_search(&self, words: &[&str]) -> bool {
        // Only search visible text. Never include the task payload or its identifiers.
        let fields = [
            self.title.as_str(),
            self.course_name.as_str(),
            platform_name(&self.platform_id),
            self.notes.as_str(),
            self.score_text.as_str(),
        ];
        if let [word] = words {
            return fields
                .iter()
                .any(|field| field.to_lowercase().contains(*word));
        }
        // A contiguous phrase contains every literal word, too. Fold each field once.
        let fields = fields.map(str::to_lowercase);
        words
            .iter()
            .all(|&word| fields.iter().any(|field| field.contains(word)))
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StatusFilter {
    #[default]
    All,
    Active,
    Exact(State),
}
#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFilter {
    #[default]
    All,
    Today,
    Next7Days,
    Next30Days,
    Overdue,
    Next24Hours,
    NoDeadline,
    Unknown,
    Custom(
        #[serde(deserialize_with = "date_bound")] Option<NaiveDate>,
        #[serde(deserialize_with = "date_bound")] Option<NaiveDate>,
    ),
}

// NaiveDate also parses unpadded dates. Keep saved dates in the editor's YYYY-MM-DD format.
fn date_bound<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<NaiveDate>, D::Error> {
    let Some(text) = Option::<String>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let date = text
        .parse::<NaiveDate>()
        .map_err(serde::de::Error::custom)?;
    if date.to_string() != text {
        return Err(serde::de::Error::custom("日期格式无效"));
    }
    Ok(Some(date))
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Priority,
    Deadline,
    Updated,
}
#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub status: StatusFilter,
    pub time: TimeFilter,
    pub sort: Sort,
    pub platform: String,
    pub course_key: String,
    pub search: String,
}
impl Filter {
    pub fn apply<'a, T: TimeZone>(
        &self,
        tasks: &'a [Task],
        now: DateTime<Utc>,
        zone: &T,
    ) -> Vec<&'a Task> {
        let text = self.search.trim().to_lowercase();
        let words: Vec<_> = text.split_whitespace().collect();
        let mut items: Vec<_> = tasks
            .iter()
            .filter(|t| {
                let status = match self.status {
                    StatusFilter::All => true,
                    StatusFilter::Active => t.active(),
                    StatusFilter::Exact(s) => s == t.state,
                };
                status
                    && (self.platform.is_empty() || t.platform_id == self.platform)
                    && (self.course_key.is_empty() || t.course_key() == self.course_key)
                    && (words.is_empty() || t.matches_search(&words))
                    && self.time.matches(t, now, zone)
            })
            .collect();
        let by_deadline = |t: &Task| {
            // Historical dates remain visible as evidence, never as an urgent sort key.
            let history = t.missing_from_platform();
            let due = t.usable_deadline().filter(|_| !history);
            (history, due.unwrap_or(DateTime::<Utc>::MAX_UTC))
        };
        items.sort_by_key(|t| &t.id);
        match self.sort {
            Sort::Priority => {
                items.sort_by_key(|t| (!t.active(), t.priority(now), by_deadline(t), &t.title))
            }
            Sort::Updated => items.sort_by_key(|t| Reverse(t.updated_at_utc)),
            Sort::Deadline => items.sort_by_key(|t| (by_deadline(t), &t.title)),
        }
        items
    }
}
impl TimeFilter {
    /// Use the same date evidence and interval boundaries for counts and list filtering.
    pub fn matches<T: TimeZone>(self, t: &Task, now: DateTime<Utc>, zone: &T) -> bool {
        use TimeFilter::*;
        match self {
            All => return true,
            _ if t.missing_from_platform() => return false,
            NoDeadline => return t.deadline_kind == DeadlineKind::None,
            Unknown => {
                return t.deadline_kind != DeadlineKind::None && t.usable_deadline().is_none();
            }
            _ => {}
        }
        let Some(d) = t.usable_deadline() else {
            return false;
        };
        let date = d.with_timezone(zone).date_naive();
        let days = (date - now.with_timezone(zone).date_naive()).num_days();
        match self {
            Overdue => d < now,
            Next24Hours => d >= now && d - now <= TimeDelta::hours(24),
            Today => days == 0,
            Next7Days => d >= now && (0..7).contains(&days),
            Next30Days => d >= now && (0..30).contains(&days),
            Custom(start, end) => {
                (start.is_some() || end.is_some())
                    && start.is_none_or(|s| s <= date)
                    && end.is_none_or(|e| date <= e)
            }
            _ => unreachable!(),
        }
    }
}
