use super::{DENIED, LIMIT, LOGIN, View};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::TcpListener,
    sync::atomic::AtomicBool,
    thread,
    time::{Duration, Instant},
};

mod local_sync;

const REQUEST_LINE: &[u8] = b"GET /api/test?page=0&limit=20 HTTP/1.1\r\n";
const MAX_HEAD: usize = 16 * 1024;

fn read_request(input: impl Read, deadline: Instant) -> io::Result<bool> {
    read_expected_request(input, deadline, REQUEST_LINE)
}

// WebView2 may open a connection without sending a request. Only an empty
// connection can be skipped. Once bytes arrive, require the entire HTTP head.
fn read_expected_request(
    mut input: impl Read,
    deadline: Instant,
    expected: &[u8],
) -> io::Result<bool> {
    let mut head = [0; MAX_HEAD];
    let mut used = 0;
    while used < head.len() {
        if Instant::now() >= deadline {
            return Err(ErrorKind::TimedOut.into());
        }
        let count = match input.read(&mut head[used..]) {
            Ok(0) if used == 0 => return Ok(false),
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if used == 0 {
                    return Ok(false);
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        // The header terminator may straddle two reads.
        let start = used.saturating_sub(3);
        used += count;
        if head[start..used].windows(4).any(|w| w == b"\r\n\r\n") {
            let line = head[..used].split_inclusive(|&b| b == b'\n').next();
            if line != Some(expected) {
                return Err(io::Error::new(ErrorKind::InvalidData, "本地请求行不符"));
            }
            return Ok(true);
        }
    }
    Err(io::Error::new(ErrorKind::InvalidData, "本地请求头过长"))
}

fn serve_once(listener: TcpListener, status: u16) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    serve_response(listener, deadline, REQUEST_LINE, status, r#"{"total":0}"#)
}

fn serve_response(
    listener: TcpListener,
    deadline: Instant,
    expected: &[u8],
    status: u16,
    body: &str,
) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    while Instant::now() < deadline {
        let (mut socket, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            Err(e) => return Err(e),
        };
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(Duration::from_millis(500)))?;
        if !read_expected_request(&socket, deadline, expected)? {
            continue;
        }
        socket.set_write_timeout(Some(Duration::from_secs(2)))?;
        let response = format!(
            "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\n\
             Cache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        return socket.write_all(response.as_bytes());
    }
    Err(ErrorKind::TimedOut.into())
}

#[test]
fn isolated_webview_reads_local_json_and_clears() {
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let view = View::new(dir.path(), &stop).unwrap();
    for (status, want) in [
        (200, None),
        (429, Some(LIMIT)),
        (401, Some(LOGIN)),
        (403, Some(DENIED)),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || serve_once(listener, status));
        let result = view.get(&format!("http://{addr}/api/test?page=0&limit=20"), &stop);
        server.join().unwrap().unwrap();
        if let Some(issue) = want {
            assert_eq!(result.err(), Some(issue));
        } else {
            assert!(result.unwrap()["total"] == 0, "本地响应中的任务总数不符");
        }
    }
    view.clear(&stop).unwrap();
}

fn read_in_memory(input: impl Read) -> io::Result<bool> {
    read_request(input, Instant::now() + Duration::from_secs(1))
}

#[test]
fn missing_content_callback_reads_only_the_loaded_json_without_another_get() {
    use std::sync::mpsc;
    let dir = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let view = View::new(dir.path(), &stop).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/api/test?page=0&limit=20",
        listener.local_addr().unwrap()
    );
    let server = thread::spawn(move || serve_once(listener, 200));
    let result = view.get(&url, &stop).unwrap();
    server.join().unwrap().unwrap();
    // The listener has closed. Simulate a missing stream after a valid navigation.
    let (tx, rx) = mpsc::channel();
    drop(tx);
    let deadline = Instant::now() + Duration::from_secs(5);
    assert!(view.read_body(&url, &rx, &stop, deadline).unwrap() == result);
    assert!(
        view.read_body(&format!("{url}0"), &rx, &stop, deadline)
            .is_err()
    );
    let (tx, rx) = mpsc::channel();
    tx.send(Err("响应超过上限")).unwrap();
    assert_eq!(
        view.read_body(&url, &rx, &stop, deadline).err(),
        Some("响应超过上限")
    );
    let stop = AtomicBool::new(true);
    assert_eq!(
        view.read_body(&url, &rx, &stop, deadline).err(),
        Some(super::CANCEL)
    );
}

#[test]
fn request_can_split_at_any_byte() {
    let head = [REQUEST_LINE, b"Host: localhost\r\n\r\n"].concat();
    for at in 0..=head.len() {
        let (first, second) = head.split_at(at);
        let input = first.chain(second);
        assert!(read_in_memory(input).unwrap(), "分片位置 {at}");
    }
}

#[test]
fn request_line_must_match_exactly() {
    for request in [
        b"GET /api/test?page=0&limit=20 HTTP/1.10\r\n\r\n".as_slice(),
        b"GET /api/tests?page=0&limit=20 HTTP/1.1\r\n\r\n",
        b"GET /api/test?page=1&limit=20 HTTP/1.1\r\n\r\n",
        b"POST /api/test?page=0&limit=20 HTTP/1.1\r\n\r\n",
        b"GET /api/test?page=0&limit=20 HTTP/1.1\nHost: localhost\r\n\r\n",
    ] {
        assert_eq!(
            read_in_memory(request).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }
}

#[test]
fn only_empty_preconnections_can_be_skipped() {
    struct FailedRead(ErrorKind);
    impl Read for FailedRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
    }

    assert!(!read_in_memory(io::empty()).unwrap());
    for kind in [ErrorKind::WouldBlock, ErrorKind::TimedOut] {
        assert!(!read_in_memory(FailedRead(kind)).unwrap());
    }
    for partial in [&REQUEST_LINE[..1], REQUEST_LINE] {
        assert_eq!(
            read_in_memory(partial).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }
    for prefix in [b"".as_slice(), REQUEST_LINE] {
        let broken = prefix.chain(FailedRead(ErrorKind::ConnectionReset));
        assert_eq!(
            read_in_memory(broken).unwrap_err().kind(),
            ErrorKind::ConnectionReset
        );
    }
    assert_eq!(
        read_request(io::empty(), Instant::now())
            .unwrap_err()
            .kind(),
        ErrorKind::TimedOut
    );
}

#[test]
fn request_head_size_is_bounded() {
    let mut head = REQUEST_LINE.to_vec();
    head.extend_from_slice(b"X-Test: ");
    head.resize(MAX_HEAD - 4, b'x');
    head.extend_from_slice(b"\r\n\r\n");
    assert!(read_in_memory(head.as_slice()).unwrap());
    head.insert(MAX_HEAD - 4, b'x');
    assert_eq!(
        read_in_memory(head.as_slice()).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
}
