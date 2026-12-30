//! The seven dashboard readers share a schema, never a selection or profile.
mod record;
mod selection;
mod summary;
use study_task_domain::Source;

pub const PORTALS: &[&str] = &[
    "chaoxing",
    "yuketang",
    "changjiang",
    "mooc",
    "xuetang",
    "zhihuishu",
    "ucampus",
];
pub fn portal_source(id: &str) -> Option<Source> {
    match id {
        "chaoxing" => Some(Source::Chaoxing),
        "yuketang" | "changjiang" => Some(Source::RainClassroom),
        "mooc" => Some(Source::Mooc),
        "xuetang" => Some(Source::Xuetang),
        "zhihuishu" => Some(Source::Zhihuishu),
        "ucampus" => Some(Source::Ucampus),
        _ => None,
    }
}
