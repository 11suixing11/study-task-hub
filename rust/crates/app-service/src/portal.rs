//! Read-only course and assignment lists. Only the browser owns a login profile.
mod crawl;
mod dates;
mod page;
mod row;
mod sites;
mod sync;
pub use crawl::{catalog, rows};
pub use dates::times;
pub use page::decode;
pub use row::{state, task};
pub use sites::{allowed, browse, home, key};
use std::collections::BTreeMap;
pub use sync::run;

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Course {
    pub key: String,
    pub name: String,
    pub url: String,
}
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Row {
    pub title: String,
    pub url: String,
    pub state: String,
    pub deadline: String,
    pub begin: String,
}
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Page {
    pub courses: Vec<Course>,
    pub rows: Vec<Row>,
    pub sections: Vec<String>,
    pub next: String,
}
#[derive(Default)]
pub struct Report {
    pub catalog: BTreeMap<String, String>,
    pub batch: study_task_store::SyncBatch,
}
