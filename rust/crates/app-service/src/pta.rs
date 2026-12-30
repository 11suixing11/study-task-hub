//! Only the five GET routes from the PTA adapter. No session material crosses this boundary.
use super::Protect;
use chrono::{DateTime, Datelike, Utc};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use study_task_domain::{DeadlineKind, Draft, Evidence, Source, State, Task};
use study_task_store::{CourseBatch, REVIEW, RetryPlan, Selection, SyncBatch};

type Result<T> = std::result::Result<T, &'static str>;
pub const LOGIN: &str = "需要重新登录";
pub const NETWORK: &str = "网络异常";
pub const CANCEL: &str = "已取消";
pub const DENIED: &str = "课程访问受限";
pub const LIMIT: &str = "请求过于频繁";
const FORMAT: &str = "未识别的数据结构";
const MISMATCH: &str = "账号或题目集归属变化";
const DUPLICATE: &str = "分页重复或数据冲突";
const CAP: &str = "达到请求上限";
const PAGE: &str = "达到分页上限";
const PROFILE: &str = "https://passport.pintia.cn/api/u/current";
#[derive(Default)]
pub struct Report {
    pub catalog: Option<BTreeMap<String, String>>,
    pub batch: SyncBatch,
}
#[derive(Default)]
struct Class {
    name: String,
    visible: bool,
    associated: BTreeSet<String>,
}
struct Reader<F> {
    get: F,
    count: usize,
}
fn id(v: &V) -> Result<String> {
    let s = match v {
        V::String(s) => s.clone(),
        V::Number(n) => n.to_string(),
        _ => return Err(FORMAT),
    };
    if s.is_empty() || s.len() > 24 || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(FORMAT);
    }
    Ok(s)
}
fn name(v: &V, max: usize) -> Result<String> {
    let s = v["name"].as_str().ok_or(FORMAT)?.trim();
    if s.is_empty() || s.encode_utf16().count() > max || s.chars().any(char::is_control) {
        return Err(FORMAT);
    }
    Ok(s.into())
}
fn key(fields: &[&str]) -> String {
    format!("pta:{:X}", Sha256::digest(json!(fields).to_string()))
}
fn scalar(v: &V) -> String {
    match v {
        V::String(s) if s.len() <= 256 && !s.chars().any(char::is_control) => s.clone(),
        V::Bool(_) | V::Number(_) => v.to_string(),
        _ => "-".into(),
    }
}
fn date(v: &V) -> Option<DateTime<Utc>> {
    let d = DateTime::parse_from_rfc3339(v.as_str()?).ok()?;
    (2000..=2100).contains(&d.year()).then_some(d.to_utc())
}
impl<F: FnMut(&str) -> Result<V>> Reader<F> {
    fn read(&mut self, url: &str) -> Result<V> {
        if self.count >= 600 {
            return Err(CAP);
        }
        self.count += 1;
        let v = (self.get)(url)?;
        if !v.is_object() {
            return Err(FORMAT);
        }
        if !v["error"].is_null() {
            return Err(match v["error"]["code"].as_str() {
                Some("USER_NOT_LOGGED_IN") => LOGIN,
                Some("PERMISSION_DENIED") => DENIED,
                _ => "平台返回错误",
            });
        }
        Ok(v)
    }
    fn profile(&mut self) -> Result<String> {
        let v = self.read(PROFILE)?;
        if v["user"].is_null()
            && ["emailLogin", "omsLogin", "studentUserLogin", "phoneLogin"]
                .iter()
                .any(|k| v[*k].is_boolean())
        {
            return Err(LOGIN);
        }
        id(&v["user"]["id"])
    }
    fn pages(
        &mut self,
        course: Option<&str>,
        mut visit: impl FnMut(&str, &V, &V) -> Result<()>,
    ) -> Result<()> {
        let (field, size) = match course {
            None => ("userGroups", 12),
            Some("") => ("problemSets", 30),
            Some(_) => ("problemSets", 20),
        };
        let mut seen = BTreeSet::new();
        let mut expected = None;
        for page in 0..100 {
            let route = match course {
                None => format!("user-groups/member-visible?page={page}&limit=12"),
                Some("") => format!(
                    "problem-sets?filter=%7B%22userGroupMemberJoinType%22%3A%22CLASS%22%7D&page={page}&limit=30&orderBy=END_AT&asc=false"
                ),
                Some(c) => {
                    format!("problem-sets/user-groups/{c}?page={page}&limit=20&orderBy=END_AT")
                }
            };
            let v = self
                .read(&format!("https://pintia.cn/api/{route}"))
                .map_err(|e| {
                    if e == DENIED && page > 0 {
                        "后续分页无权限"
                    } else {
                        e
                    }
                })?;
            let total = v["total"]
                .as_u64()
                .or_else(|| v["total"].as_str()?.parse().ok())
                .filter(|n| *n <= 1_000_000)
                .ok_or(FORMAT)? as usize;
            let rows = v[field].as_array().ok_or(FORMAT)?;
            if *expected.get_or_insert(total) != total || rows.len() != size.min(total - seen.len())
            {
                return Err(FORMAT);
            }
            for row in rows {
                let k = id(&row["id"])?;
                if !seen.insert(k.clone()) {
                    return Err(DUPLICATE);
                }
                visit(&k, row, &v)?;
            }
            if seen.len() == total {
                return Ok(());
            }
        }
        Err(PAGE)
    }
    fn catalog(&mut self) -> Result<BTreeMap<String, Class>> {
        let mut classes = BTreeMap::<String, Class>::new();
        let mut add = |row: &V, set: Option<&str>| {
            match row["type"].as_str() {
                Some("NORMAL_USER" | "COLLABORATE_USER") => return Ok(false),
                Some("STUDENT_USER" | "LEGACY") => (),
                _ => return Err(FORMAT),
            }
            let label = name(row, 200)?;
            let c = classes.entry(id(&row["id"])?).or_default();
            if !c.name.is_empty() && c.name != label {
                return Err(DUPLICATE);
            }
            c.name = label;
            if let Some(s) = set {
                if !c.associated.insert(s.into()) {
                    return Err(DUPLICATE);
                }
            } else {
                c.visible = true
            }
            Ok(true)
        };
        self.pages(None, |_, row, _| add(row, None).map(|_| ()))?;
        self.pages(Some(""), |set, row, v| {
            name(row, 300)?;
            let members = v["userGroupsByProblemSetId"][set]["items"]
                .as_array()
                .filter(|a| a.len() <= 200)
                .ok_or(FORMAT)?;
            let mut count = 0;
            for member in members {
                count += usize::from(add(member, Some(set))?)
            }
            if count == 0 {
                return Err(FORMAT);
            }
            Ok(())
        })?;
        Ok(classes)
    }
    fn collect(
        &mut self,
        sel: Option<&Selection>,
        protect: &impl Protect,
        report: &mut Report,
    ) -> Result<()> {
        report.batch.failed_stage = Some("选课检查");
        if let Some(plan) = &report.batch.retry {
            if !sel.is_some_and(|s| plan.matches(s)) {
                return Err("选课已变更，请刷新后重试");
            }
        }
        report.batch.failed_stage = Some("登录检查");
        let account = self.profile()?;
        report.batch.failed_stage = Some("课程目录");
        let classes = self.catalog()?;
        if self.profile()? != account {
            return Err(MISMATCH);
        }
        let catalog: BTreeMap<_, _> = classes
            .iter()
            .map(|(i, c)| (key(&["official", &account, "class", i]), c.name.clone()))
            .collect();
        report.catalog = Some(catalog.clone());
        let Some(sel) = sel else { return Ok(()) };
        report.batch.failed_stage = Some("选课检查");
        if sel.keys.is_empty() || !sel.keys.iter().all(|k| catalog.contains_key(k)) {
            return Err("已选课程与当前账号目录不符");
        }
        // Verify the entire saved selection against the current account, even
        // though only the failed subset needs per-class and per-set requests.
        let targets = report
            .batch
            .retry
            .as_ref()
            .map_or(&sel.keys, RetryPlan::keys);
        report.batch.failed_stage = Some("题目集读取");
        for (i, c) in classes {
            let course = key(&["official", &account, "class", &i]);
            if !targets.contains(&course) {
                continue;
            }
            let mut batch = CourseBatch {
                key: course,
                name: c.name.clone(),
                ..Default::default()
            };
            let mut sets = BTreeSet::new();
            let list = self.pages(Some(&i), |s, row, _| {
                name(row, 300)?;
                sets.insert(s.to_owned());
                Ok(())
            });
            // The associated catalog can supply rows, but cannot prove absence.
            let authoritative = list.is_ok();
            match list {
                Err(DENIED) if !c.visible && !c.associated.is_empty() => sets = c.associated,
                Err(e @ (LOGIN | LIMIT | CANCEL | CAP)) => return Err(e),
                Err(e) => batch.issue = Some(e),
                Ok(()) if !c.associated.is_subset(&sets) => batch.issue = Some(DUPLICATE),
                _ => (),
            }
            batch.observed = sets.len();
            if batch.issue.is_none() {
                for set in sets {
                    let row = self
                        .read(&format!("https://pintia.cn/api/problem-sets/{set}/exams"))
                        .and_then(|v| task(&v, &account, &i, &c.name, &set));
                    match row {
                        Ok(t) => {
                            if t.platform_observed_state.is_none()
                                || t.deadline_kind == DeadlineKind::Unknown
                            {
                                batch.issue.get_or_insert(REVIEW);
                            }
                            let link = protect
                                .seal(&format!(
                                    "https://pintia.cn/problem-sets/{set}/exam/overview"
                                ))
                                .map_err(|_| "无法保护任务地址")?;
                            batch.rows.push((t, link));
                        }
                        Err(e @ (MISMATCH | LOGIN | LIMIT | CANCEL | CAP)) => return Err(e),
                        Err(e) => batch.issue = Some(e),
                    }
                }
                // A status/time review still has a row for every identified set.
                batch.membership_complete = authoritative && batch.rows.len() == batch.observed;
            }
            report.batch.courses.push(batch);
        }
        report.batch.failed_stage = Some("账号复核");
        if self.profile()? != account {
            return Err(MISMATCH);
        }
        Ok(())
    }
}
pub fn run(
    get: impl FnMut(&str) -> Result<V>,
    selection: Option<&Selection>,
    protect: &impl Protect,
) -> Report {
    run_scoped(get, selection, None, protect)
}
pub fn run_scoped(
    get: impl FnMut(&str) -> Result<V>,
    selection: Option<&Selection>,
    retry: Option<&RetryPlan>,
    protect: &impl Protect,
) -> Report {
    let mut reader = Reader { get, count: 0 };
    let mut report = Report::default();
    report.batch.retry = retry.cloned();
    if let Err(e) = reader.collect(selection, protect, &mut report) {
        report.batch.courses.clear();
        report.batch.issue = Some(e);
        if matches!(e, LOGIN | MISMATCH | CANCEL) {
            report.catalog = None
        }
    } else {
        report.batch.failed_stage = None;
    }
    report.batch.requests = reader.count;
    report
}
fn task(v: &V, account: &str, course: &str, course_name: &str, set: &str) -> Result<Task> {
    let s = &v["problemSet"];
    let e = &v["exam"];
    if id(&s["id"])? != set {
        return Err(MISMATCH);
    }
    let has = e.is_object();
    if !has && !e.is_null() {
        return Err(FORMAT);
    }
    if has
        && (id(&e["userId"])? != account || id(&e["problemSetId"])? != set || id(&e["id"]).is_err())
    {
        return Err(MISMATCH);
    }
    let regular = matches!(s["type"].as_str(), Some("EXERCISE" | "RANDOM_GENERATION"))
        && (s.get("feature").is_none()
            || matches!(s["feature"].as_str(), Some("" | "NONE" | "RANDOM")));
    let ended = e.get("ended").map_or(Some(false), V::as_bool);
    let state = match (
        regular,
        has,
        v["status"].as_str(),
        e["status"].as_str(),
        ended,
    ) {
        (true, false, Some("READY" | "PENDING" | "END"), _, _)
        | (true, true, _, Some("PROCESSING"), Some(false)) => Some(State::Pending),
        (true, true, _, Some("END"), Some(true)) => Some(State::Completed),
        _ => None,
    };
    let start = date(&s["startAt"]);
    let end = date(&s["endAt"]);
    let time = scalar(&s["timeType"]);
    let personal = has && ended == Some(false);
    let deadline = if matches!(time.as_str(), "FIXED_DURATION" | "FIXED_TIME")
        && start.zip(end).is_some_and(|(a, b)| a <= b)
        && ended.is_some()
    {
        if personal {
            date(&e["endAt"]).filter(|d| Some(*d) >= start)
        } else {
            end
        }
    } else {
        None
    };
    let kind = if time == "ALWAYS_AVAILABLE" {
        DeadlineKind::None
    } else if deadline.is_some() {
        DeadlineKind::Known
    } else {
        DeadlineKind::Unknown
    };
    let now = Utc::now();
    let mut t = Task::manual(
        Draft {
            title: name(s, 300)?,
            platform_id: "pta".into(),
            course_name: course_name.into(),
            begin_utc: start,
            deadline_kind: kind,
            deadline_utc: deadline,
            ..Default::default()
        },
        now,
    )
    .map_err(|_| FORMAT)?;
    t.source = Source::Pta;
    t.source_key = Some(key(&[account, "class", course, "problem-set", set]));
    t.recording_course_key = key(&["official", account, "class", course]);
    t.state = State::NeedsReview;
    if deadline.is_some() {
        t.deadline_evidence = Evidence::PlatformDate
    }
    t.observe(state, "explicit", now);
    let raw = format!(
        "{} · 答卷 {} · ended {}",
        scalar(&v["status"]),
        scalar(&e["status"]),
        scalar(&e["ended"])
    );
    let evidence = format!(
        "{} · {} 至 {} · 个人截止 {} · 依据 {}",
        time,
        scalar(&s["startAt"]),
        scalar(&s["endAt"]),
        scalar(&e["endAt"]),
        if kind == DeadlineKind::Unknown {
            "待核对"
        } else if kind == DeadlineKind::None {
            "无截止"
        } else if personal {
            "exam.endAt"
        } else {
            "problemSet.endAt"
        }
    );
    t.metadata.insert("PlatformStatusText".into(), json!(raw));
    t.metadata.insert("PlatformTitle".into(), json!(t.title));
    t.metadata
        .insert("DisplayedTimeText".into(), json!(evidence));
    t.metadata.insert("CollectedAtUtc".into(), json!(now));
    t.metadata.insert(
        "NeedsVerification".into(),
        json!(state.is_none() || kind == DeadlineKind::Unknown),
    );
    Ok(t)
}
