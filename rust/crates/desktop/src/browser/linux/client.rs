use super::*;
use serde_json::Value;
use std::{
    cell::RefCell,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, Instant},
};
use study_webview_linux::{Fault, Reply, read_frame, write_frame};

fn message(fault: Fault) -> &'static str {
    match fault {
        Fault::Init => INIT,
        Fault::Profile => "登录目录权限异常或正在使用",
        Fault::Cancel => CANCEL,
        Fault::Changed => CHANGED,
        Fault::Hidden => "请先恢复学习窗口",
        Fault::Blocked => BLOCKED,
        Fault::Login => LOGIN,
        Fault::Denied => DENIED,
        Fault::Rate => LIMIT,
        Fault::Network => NETWORK,
        Fault::Invalid => "未识别的数据结构",
        Fault::Size => "响应超过上限",
        Fault::Script => "无法读取学习页面的操作结果",
    }
}

type JobMessage = (Request, SyncSender<Reply>);
pub(super) struct Client {
    child: RefCell<Child>,
    input: Option<SyncSender<JobMessage>>,
}

impl Client {
    pub(super) fn new(
        path: &Path,
        platform: &str,
        purpose: Purpose,
        stop: &AtomicBool,
    ) -> Outcome<Self> {
        check(stop)?;
        let exe = std::env::current_exe().map_err(|_| INIT)?;
        let dir = exe.parent().ok_or(INIT)?;
        #[cfg(test)]
        let dir = dir
            .ancestors()
            .take(5)
            .find(|d| d.join("study-webview-linux").is_file())
            .ok_or(INIT)?;
        let mut child = Command::new(dir.join("study-webview-linux"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env_remove("WEBKIT_INSPECTOR_SERVER")
            .env_remove("WEBKIT_INSPECTOR_HTTP_SERVER")
            .env_remove("WEBKIT_DEBUG")
            .spawn()
            .map_err(|_| "无法运行 WebKitGTK 助手")?;
        let mut writer = child.stdin.take().ok_or(INIT)?;
        let mut reader = child.stdout.take().ok_or(INIT)?;
        let (tx, rx) = mpsc::sync_channel::<JobMessage>(1);
        let client = Self {
            child: RefCell::new(child),
            input: Some(tx),
        };
        // The deadline applies to blocked writes as well as reads.
        thread::Builder::new()
            .name("webkit-pipes".into())
            .spawn(move || {
                while let Ok((request, reply)) = rx.recv() {
                    if write_frame(&mut writer, &request).is_err() {
                        break;
                    }
                    let Ok(result) = read_frame(&mut reader) else {
                        break;
                    };
                    if reply.send(result).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| INIT)?;
        client.call(
            Request::Begin {
                profile: path.to_owned(),
                platform: platform.to_owned(),
                purpose,
            },
            stop,
        )?;
        Ok(client)
    }

    fn abort(&self) {
        let mut child = self.child.borrow_mut();
        let _ = child.kill();
        let _ = child.wait();
    }

    pub(super) fn step(&self, stop: &AtomicBool) -> Outcome<()> {
        thread::sleep(Duration::from_millis(10));
        if check(stop).is_err() {
            self.abort();
            return Err(CANCEL);
        }
        match self.child.borrow_mut().try_wait() {
            Ok(None) => Ok(()),
            _ => Err(CANCEL),
        }
    }

    pub(super) fn call(&self, request: Request, stop: &AtomicBool) -> Outcome<Value> {
        let seconds = match request {
            Request::Login => 900,
            Request::List { .. } => 31,
            _ => 26,
        };
        self.call_until(request, stop, Instant::now() + Duration::from_secs(seconds))
    }

    pub(super) fn call_until(
        &self,
        request: Request,
        stop: &AtomicBool,
        until: Instant,
    ) -> Outcome<Value> {
        if check(stop).is_err() {
            self.abort();
            return Err(CANCEL);
        }
        if Instant::now() >= until {
            return Err(NETWORK);
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.input
            .as_ref()
            .ok_or(INIT)?
            .try_send((request, tx))
            .map_err(|_| INIT)?;
        loop {
            if check(stop).is_err() || Instant::now() >= until {
                self.abort();
                check(stop)?;
                return Err(NETWORK);
            }
            match rx.recv_timeout(Duration::from_millis(12)) {
                Ok(value) => {
                    check(stop)?;
                    return value.map_err(message);
                }
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => {
                    self.abort();
                    return Err("WebKitGTK 助手已断开");
                }
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.input.take(); // EOF lets WebKit close the profile before the next job.
        let deadline = Instant::now() + Duration::from_millis(800);
        while Instant::now() < deadline {
            if !matches!(self.child.get_mut().try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        self.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires Xvfb and the adjacent Linux helper binary"]
    fn linux_timeout_reaps_a_stalled_helper_even_during_write() {
        let dir = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let client = Client::new(dir.path(), "demo", Purpose::Classroom, &stop).unwrap();
        let pid = client.child.borrow().id();
        // SAFETY: this child is still owned and unreaped; SIGSTOP pauses only
        // the synthetic demo helper so that the pipe will fill.
        assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGSTOP) }, 0);
        let result = client.call_until(
            Request::Open(Some("x".repeat(1024 * 1024))),
            &stop,
            Instant::now() + Duration::from_millis(200),
        );
        assert!(matches!(result, Err(NETWORK)));
        assert!(client.child.borrow_mut().try_wait().unwrap().is_some());
    }
}
