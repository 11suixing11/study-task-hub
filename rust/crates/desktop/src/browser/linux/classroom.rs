use super::*;
use serde_json::Value;
use std::cell::RefCell;
use study_webview_linux::Document;

const ADDRESS: &str = "请使用所选平台的官方页面";

struct Preview {
    document: Document,
    reviewed: bool,
    filled: bool,
}

pub(crate) struct Page {
    client: Client,
    platform: String,
    preview: RefCell<Option<Preview>>,
}

impl Page {
    pub(crate) fn open(
        path: &Path,
        platform: &str,
        url: Option<&str>,
        stop: &AtomicBool,
    ) -> Outcome<Self> {
        match (platform, url) {
            ("demo", None) => {}
            ("demo", Some(_)) | (_, None) => return Err(ADDRESS),
            (_, Some(address)) => {
                study_task_app::official(platform, address).map_err(|_| ADDRESS)?
            }
        }
        let client = Client::new(path, platform, Purpose::Classroom, stop)?;
        client.call(Request::Open(url.map(str::to_owned)), stop)?;
        Ok(Self {
            client,
            platform: platform.into(),
            preview: RefCell::default(),
        })
    }

    pub(crate) fn step(&self, stop: &AtomicBool) -> Outcome<()> {
        self.client.step(stop)
    }

    pub(crate) fn execute(&self, cmd: &Value, stop: &AtomicBool) -> Outcome<Value> {
        let op = cmd["op"].as_str().ok_or("缺少学习操作")?;
        let quiz = matches!(op, "scan" | "fill" | "submit");
        if !quiz && !matches!(op, "play" | "pause" | "tick" | "receipt") {
            return Err("不支持此学习操作");
        }
        // Consume before any fallible call. No error, lost reply, or second click
        // can reuse the previous document's one-shot authorization.
        let prior = if quiz { self.preview.take() } else { None };
        let document: Document = serde_json::from_value(self.client.call(Request::Snapshot, stop)?)
            .map_err(|_| CHANGED)?;
        if self.platform == "demo" {
            if document.source != "about:blank" {
                return Err(ADDRESS);
            }
        } else {
            study_task_app::official(&self.platform, &document.source).map_err(|_| ADDRESS)?;
        }
        let review = cmd["review"] == true;
        if quiz {
            match &prior {
                None if op == "scan" && !review => (),
                Some(old)
                    if old.document == document
                        && (op != "submit" || (old.reviewed && old.filled)) =>
                {
                    ()
                }
                _ => return Err(CHANGED),
            }
        }
        let script = crate::study::script(&self.platform, cmd, &document.source);
        let reply = self.client.call(
            Request::Execute {
                document: document.clone(),
                op: op.into(),
                script,
            },
            stop,
        )?;
        let status = reply["status"].as_str().ok_or(CHANGED)?;
        if matches!((op, status), ("scan", "scanned") | ("fill", "filled")) {
            let reviewed = if op == "scan" {
                review && reply["complete"] == true
            } else {
                cmd["requireComplete"] != true && prior.is_some_and(|p| p.reviewed)
            };
            let filled = op == "fill"
                && cmd["expected"].as_array().is_some_and(|items| {
                    !items.is_empty() && reply["count"].as_u64() == Some(items.len() as u64)
                });
            self.preview.replace(Some(Preview {
                document,
                reviewed,
                filled,
            }));
        }
        Ok(reply)
    }
}
