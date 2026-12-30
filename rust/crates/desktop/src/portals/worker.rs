use crate::browser::portal::{self, Job};
use chrono::{DateTime, Utc};
use eframe::egui;
use std::{
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
    },
};
use study_task_app::portal::Report;
use study_task_store::{PORTALS, Selection};

const CANCELLED: &str = "已取消";
const INTERRUPTED: &str = "平台任务线程中断";
const PROFILE_ERROR: &str = "平台登录目录不可用";

fn check_dir(path: &Path) -> Result<(), &'static str> {
    let meta = fs::symlink_metadata(path).map_err(|_| PROFILE_ERROR)?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(PROFILE_ERROR);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(PROFILE_ERROR);
        }
    }
    Ok(())
}

fn profile(base: &Path, id: &str) -> Result<PathBuf, &'static str> {
    let base = std::path::absolute(base).map_err(|_| PROFILE_ERROR)?;
    let mut path = PathBuf::new();
    for part in base.components() {
        path.push(part);
        if !matches!(part, Component::Prefix(_)) {
            check_dir(&path)?;
        }
    }
    // 逐级检查目录，避免在已存在的链接下创建子目录。
    for part in ["sync-profiles", id] {
        path.push(part);
        if let Err(e) = fs::create_dir(&path)
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(PROFILE_ERROR);
        }
        check_dir(&path)?;
    }
    Ok(path)
}

pub(super) struct Work {
    pub(super) id: String,
    pub(super) job: Job,
    pub(super) sel: Selection,
    pub(super) started: DateTime<Utc>,
    stop: Arc<AtomicBool>,
    rx: Option<mpsc::Receiver<Result<Report, &'static str>>>,
}

impl Work {
    pub(super) fn start(
        base: &Path,
        id: &str,
        job: Job,
        sel: Selection,
        ctx: &egui::Context,
    ) -> Result<Self, &'static str> {
        let id = PORTALS
            .iter()
            .copied()
            .find(|&known| known == id)
            .ok_or("不支持的平台")?;
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let work = Self {
            id: id.to_owned(),
            job,
            sel: sel.clone(),
            started: Utc::now(),
            stop: stop.clone(),
            rx: Some(rx),
        };
        let base = base.to_owned();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("portal-worker".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| {
                    if stop.load(Ordering::Acquire) {
                        return Err(CANCELLED);
                    }
                    let path = profile(&base, id)?;
                    if stop.load(Ordering::Acquire) {
                        return Err(CANCELLED);
                    }
                    portal::run(&path, id, job, &sel, &stop)
                })
                .unwrap_or(Err(INTERRUPTED));
                let _ = tx.send(result);
                ctx.request_repaint();
            })
            .map_err(|_| "无法启动平台任务")?;
        Ok(work)
    }

    pub(super) fn poll(&mut self) -> Option<Result<Report, &'static str>> {
        // 取消后仍等浏览器释放目录，再通知界面可以开始下一次任务。
        let result = match self.rx.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(INTERRUPTED),
        };
        self.rx = None;
        Some(if self.stop.load(Ordering::Acquire) {
            Err(CANCELLED)
        } else {
            result
        })
    }

    pub(super) fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending() -> (Work, mpsc::Sender<Result<Report, &'static str>>) {
        let (tx, rx) = mpsc::channel();
        let work = Work {
            id: "yuketang".into(),
            job: Job::Sync,
            sel: Selection::default(),
            started: Utc::now(),
            stop: Arc::new(AtomicBool::new(false)),
            rx: Some(rx),
        };
        (work, tx)
    }

    #[test]
    fn cancellation_discards_late_and_already_queued_reports() {
        for queued in [false, true] {
            let (mut work, tx) = pending();
            if !queued {
                work.cancel();
                assert!(work.stop.load(Ordering::Acquire));
                assert!(work.poll().is_none());
            }
            assert!(tx.send(Ok(Report::default())).is_ok());
            if queued {
                work.cancel();
            }
            assert!(matches!(work.poll(), Some(Err(CANCELLED))));
            assert!(work.poll().is_none());
        }
    }

    #[test]
    fn drop_signals_stop_and_releases_receiver() {
        let (work, tx) = pending();
        let stop = work.stop.clone();
        drop(work);
        assert!(stop.load(Ordering::Acquire));
        assert!(tx.send(Ok(Report::default())).is_err());
    }

    #[test]
    fn completion_and_disconnect_are_reported_once() {
        let (mut work, tx) = pending();
        assert!(work.poll().is_none());
        assert!(tx.send(Ok(Report::default())).is_ok());
        drop(tx);
        assert!(matches!(work.poll(), Some(Ok(_))));
        assert!(work.poll().is_none());

        let (mut work, tx) = pending();
        drop(tx);
        assert!(matches!(work.poll(), Some(Err(INTERRUPTED))));
        assert!(work.poll().is_none());
    }

    #[test]
    fn rejects_unlisted_platform_before_spawning() {
        let ctx = egui::Context::default();
        for id in ["", "../mooc", "MOOC", "pta"] {
            let result = Work::start(Path::new(""), id, Job::Clear, Selection::default(), &ctx);
            assert!(result.is_err());
        }
    }

    #[test]
    fn profiles_are_separate_and_must_be_directories() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("sync-profiles");
        for id in ["yuketang", "changjiang", "yuketang"] {
            assert_eq!(profile(dir.path(), id), Ok(root.join(id)));
            assert!(root.join(id).is_dir());
        }
        fs::write(root.join("mooc"), []).unwrap();
        assert_eq!(profile(dir.path(), "mooc"), Err(PROFILE_ERROR));
    }

    #[cfg(any(unix, windows))]
    #[cfg_attr(windows, ignore = "需要系统允许创建目录符号链接")]
    #[test]
    fn linked_parent_is_rejected_before_creating_the_profile() {
        #[cfg(unix)]
        use std::os::unix::fs::symlink as link_dir;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_dir as link_dir;

        let dir = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        link_dir(target.path(), dir.path().join("sync-profiles")).unwrap();
        assert_eq!(profile(dir.path(), "mooc"), Err(PROFILE_ERROR));
        assert!(!target.path().join("mooc").exists());
    }
}
