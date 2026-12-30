//! Desktop use cases with injectable platform protection and notifications.
mod edit;
pub mod portal;
pub mod pta;
use chrono::{DateTime, Utc};
pub use edit::{save, save_resolved};
use study_task_domain::{Kind, Task};
use study_task_store::{Repository, StoreError};
use url::Url;
type Result<T> = std::result::Result<T, StoreError>;
pub trait Protect {
    fn seal(&self, address: &str) -> Result<Vec<u8>>;
    fn open(&self, cipher: &[u8]) -> Result<String>;
}
pub fn official(platform: &str, address: &str) -> Result<()> {
    let invalid = StoreError::UnsafeAddress;
    if !address.starts_with("https://")
        || address.len() > 16384
        || address.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '\\' | '"' | '\'' | '<' | '>')
        })
    {
        return Err(invalid);
    }
    let url = Url::parse(address).map_err(|_| StoreError::UnsafeAddress)?;
    let host = url.host_str().ok_or(StoreError::UnsafeAddress)?;
    let domains: &[&str] = match platform {
        "pta" => &["pintia.cn"],
        "chaoxing" => &["chaoxing.com", "xuexitong.com"],
        "mooc" => &["icourse163.org"],
        "yuketang" | "changjiang" => &["yuketang.cn"],
        "ucampus" | "uai" => &["unipus.cn"],
        "xuetang" => &["xuetangx.com"],
        "zhihuishu" => &["zhihuishu.com"],
        "fif" => &["fifedu.com"],
        _ => return Err(invalid),
    };
    if url.port().is_some()
        || address[8..]
            .split(['/', '?', '#'])
            .next()
            .is_none_or(|a| a.contains('@') || a.is_empty())
        || !domains
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}")))
    {
        return Err(invalid);
    }
    Ok(())
}
pub fn read_link(repo: &Repository, protect: &impl Protect, t: &Task) -> Result<Option<String>> {
    repo.link(t)?
        .map(|v| {
            let address = protect.open(&v)?;
            official(&t.platform_id, &address)?;
            Ok(address)
        })
        .transpose()
}
pub enum Address<'a> {
    Keep,
    Set(&'a str),
}
pub fn deliver(
    repo: &mut Repository,
    now: DateTime<Utc>,
    send: impl FnOnce(&str, &str) -> bool,
) -> Result<Option<bool>> {
    let claims = repo.claim(now)?;
    let Some(first) = claims.first() else {
        return Ok(None);
    };
    let label = match first.kind {
        Kind::DueSoon => "24 小时内截止",
        Kind::Overdue => "任务已逾期",
        Kind::NewTask => "新任务",
        Kind::PlatformChanged => "官网要求已变化",
    };
    let summary = if claims.len() > 1 {
        format!("共 {} 条提醒，请打开学习清单查看。", claims.len())
    } else if first.title.is_empty() {
        format!("{label}，请打开学习清单查看。")
    } else {
        format!("{label} · {}", first.title)
    };
    let accepted = send("学习任务中心", &summary);
    repo.settle(&claims, accepted, now)?;
    Ok(Some(accepted))
}
