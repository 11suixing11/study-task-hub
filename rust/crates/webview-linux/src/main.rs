//! This binary must own the GTK main thread. WebKit never runs in the egui process.
#![cfg(target_os = "linux")]

pub(crate) mod navigation;
mod profile;
mod session;
pub(crate) mod view;

use std::{io, sync::mpsc, thread, time::Duration};
use study_webview_linux::{Fault, Reply, Request, read_frame, write_frame};

pub(crate) fn main() {
    if ["WEBKIT_INSPECTOR_SERVER", "WEBKIT_INSPECTOR_HTTP_SERVER"]
        .iter()
        .any(|name| std::env::var_os(name).is_some())
    {
        return;
    }
    // SAFETY: set the process mask before starting any threads or WebKit processes.
    unsafe {
        libc::umask(0o077);
    }
    let (tx, rx) = mpsc::sync_channel::<Request>(1);
    thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(msg) = read_frame(&mut input) {
            if tx.send(msg).is_err() {
                break;
            }
        }
    });
    let mut output = io::stdout().lock();
    let Ok(Request::Begin {
        profile,
        platform,
        purpose,
    }) = rx.recv_timeout(Duration::from_secs(10))
    else {
        return;
    };
    let mut session = match gtk::init()
        .map_err(|_| Fault::Init)
        .and_then(|_| session::Session::new(&profile, &platform, purpose))
    {
        Ok(session) => session,
        Err(issue) => {
            let _ = write_frame(&mut output, &Reply::Err(issue));
            return;
        }
    };
    if write_frame(&mut output, &Reply::Ok(serde_json::Value::Null)).is_err() {
        return;
    }
    loop {
        view::pump();
        if session.closed() {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(8)) {
            Ok(request) => {
                let result = session.handle(request);
                if write_frame(&mut output, &result).is_err() {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => (),
        }
    }
}
