use super::*;
use std::cell::RefCell;
use study_task_android_bridge::Review;

const DEMO: &str = include_str!("../../study/demo.html");

pub(crate) struct Page {
    view: View,
    platform: String,
    review: RefCell<Review>,
}

impl Page {
    pub(crate) fn open(
        path: &Path,
        platform: &str,
        url: Option<&str>,
        stop: &AtomicBool,
    ) -> Outcome<Self> {
        let (target, html) = match (platform, url) {
            ("demo", None) => (study_task_android_bridge::DEMO_URL, DEMO),
            ("demo", _) | (_, None) => return Err(BLOCKED),
            (_, Some(url)) => {
                study_task_app::official(platform, url).map_err(|_| BLOCKED)?;
                (url, "")
            }
        };
        let view = View::new(path, platform, Action::Study, stop)?;
        view.request(Action::Study, target, 0, html, stop, until(30))?;
        Ok(Self {
            view,
            platform: platform.into(),
            review: RefCell::default(),
        })
    }

    pub(crate) fn step(&self, stop: &AtomicBool) -> Outcome<()> {
        self.view.check(stop)?;
        std::thread::sleep(Duration::from_millis(16));
        self.view.check(stop)
    }

    fn document(&self, stop: &AtomicBool) -> Outcome<Document> {
        Ok(self
            .view
            .request(Action::Inspect, "", 0, "", stop, until(25))?
            .document)
    }

    pub(crate) fn execute(&self, cmd: &Value, stop: &AtomicBool) -> Outcome<Value> {
        let doc = self.document(stop)?;
        self.review.borrow_mut().begin(cmd, &doc)?;
        if cmd["op"] == "submit" {
            // A one-shot native dialog, independent of any controls in the page.
            self.view.request(
                Action::Confirm,
                &doc.source,
                doc.generation,
                "",
                stop,
                until(90),
            )?;
        }
        if self.document(stop)? != doc {
            return Err(CHANGED);
        }
        let script = crate::study::script(&self.platform, cmd, &doc.source);
        let reply = evaluate(&self.view, &doc, &script, stop, until(25))?;
        if !reply["status"].is_string() {
            return Err("学习页面返回内容异常");
        }
        self.review.borrow_mut().finish(cmd, doc, &reply);
        Ok(reply)
    }
}
