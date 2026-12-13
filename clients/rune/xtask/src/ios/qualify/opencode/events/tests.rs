//! The `/api/event` capture over real loopback sockets: frames, heartbeats,
//! clean EOF versus a stop, and the payload-free exit classification.

use std::net::TcpListener;

use super::*;

#[test]
fn the_capture_dechunks_the_service_event_stream() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = concat!(
        "data: {\"type\":\"form.created\",\"data\":{}}\n\n",
        "data: {\"type\":\"form.replied\",\"data\":{}}\n\n",
    );
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = stream.read(&mut request);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
             Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
            body.len()
        )
        .unwrap();
    });
    let capture = Capture::start(&format!("http://127.0.0.1:{port}"), "pw").unwrap();
    // The clean zero-length chunk ends the stream before `finish` stops it.
    assert!(
        capture
            .wait_for(Duration::from_secs(2), |_| false)
            .is_none()
    );
    let (frames, status) = capture.finish_with_status();
    server.join().unwrap();
    assert_eq!(frames.len(), 2, "{frames:?}");
    assert_eq!(frames[0]["type"], "form.created");
    assert_eq!(frames[1]["type"], "form.replied");
    assert_eq!(status.disposition, Disposition::Eof, "{status:?}");
    assert_eq!(status.chunks_read, 1, "{status:?}");
    assert!(
        status.bytes_read > u64::try_from(body.len()).unwrap(),
        "the headers and chunk framing are bytes too: {status:?}"
    );
    assert!(status.last_byte_unix_ms.is_some(), "{status:?}");
    assert!(status.ended_unix_ms >= status.started_unix_ms, "{status:?}");
}

#[test]
fn heartbeats_advance_the_last_byte_and_stop_is_classified() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = stream.read(&mut request);
        let heartbeat = ": keepalive\n\n";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
             Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{heartbeat}\r\n",
            heartbeat.len()
        )
        .unwrap();
        stream.flush().unwrap();
        thread::sleep(Duration::from_millis(500));
    });
    let capture = Capture::start(&format!("http://127.0.0.1:{port}"), "pw").unwrap();
    thread::sleep(Duration::from_millis(250));
    let (frames, status) = capture.finish_with_status();
    server.join().unwrap();
    assert!(
        frames.is_empty(),
        "a heartbeat is not a JSON event: {frames:?}"
    );
    assert_eq!(status.disposition, Disposition::Stopped, "{status:?}");
    assert_eq!(status.chunks_read, 1, "{status:?}");
    assert!(status.bytes_read > 0, "{status:?}");
    assert!(status.last_byte_unix_ms.is_some(), "{status:?}");
}

#[test]
fn malformed_chunks_are_not_a_clean_end() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = stream.read(&mut request);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
             Transfer-Encoding: chunked\r\n\r\nzz\r\n"
        )
        .unwrap();
        thread::sleep(Duration::from_millis(500));
    });
    let capture = Capture::start(&format!("http://127.0.0.1:{port}"), "pw").unwrap();
    assert!(
        capture
            .wait_for(Duration::from_secs(2), |_| false)
            .is_none()
    );
    let (frames, status) = capture.finish_with_status();
    server.join().unwrap();
    assert!(frames.is_empty(), "{frames:?}");
    assert_eq!(status.disposition, Disposition::InvalidChunk, "{status:?}");
}

#[test]
fn a_non_event_stream_response_is_bad_headers() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = stream.read(&mut request);
        write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        thread::sleep(Duration::from_millis(500));
    });
    let capture = Capture::start(&format!("http://127.0.0.1:{port}"), "pw").unwrap();
    assert!(
        capture
            .wait_for(Duration::from_secs(2), |_| false)
            .is_none()
    );
    let (frames, status) = capture.finish_with_status();
    server.join().unwrap();
    assert!(frames.is_empty(), "{frames:?}");
    assert_eq!(status.disposition, Disposition::BadHeaders, "{status:?}");
}

#[test]
fn wait_for_wakes_on_a_matching_frame_and_returns_none_on_eof() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = stream.read(&mut request);
        let first = "data: {\"type\":\"server.connected\",\"data\":{}}\n\n";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
             Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n",
            first.len()
        )
        .unwrap();
        stream.flush().unwrap();
        thread::sleep(Duration::from_millis(60));
        let second = "data: {\"type\":\"plugin.updated\",\"location\":{\"directory\":\"/tmp/work\"},\"created\":1234}\n\n";
        write!(stream, "{:x}\r\n{second}\r\n0\r\n\r\n", second.len()).unwrap();
        stream.flush().unwrap();
    });
    let capture = Capture::start(&format!("http://127.0.0.1:{port}"), "pw").unwrap();
    assert!(
        capture
            .wait_for(Duration::from_secs(2), |ev| {
                ev["type"].as_str() == Some("server.connected")
            })
            .is_some()
    );
    let plugin = capture
        .wait_for(Duration::from_secs(2), |ev| {
            ev["type"].as_str() == Some("plugin.updated")
                && ev["location"]["directory"].as_str() == Some("/tmp/work")
        })
        .unwrap();
    assert_eq!(plugin["created"].as_u64(), Some(1234));
    // Once the stream closes, waiting for a missing event returns immediately.
    let started = Instant::now();
    assert!(
        capture
            .wait_for(Duration::from_secs(5), |ev| {
                ev["type"].as_str() == Some("never.arrives")
            })
            .is_none()
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    let _ = capture.finish();
    server.join().unwrap();
}

#[test]
fn basic_auth_encodes_the_service_credential() {
    assert_eq!(basic("pw"), "b3BlbmNvZGU6cHc=");
    assert_eq!(basic("a"), "b3BlbmNvZGU6YQ==");
    assert_eq!(basic("ab"), "b3BlbmNvZGU6YWI=");
}

#[test]
fn sse_frames_join_data_lines_and_skip_heartbeats() {
    let value = frame("data: {\"type\":\"form.created\",\"data\":{}}").unwrap();
    assert_eq!(value["type"], "form.created");
    assert!(frame(": heartbeat").is_none());
    assert!(frame("data: not json").is_none());
}

#[test]
fn chunk_parsing_finds_the_boundary() {
    let mut buffer = b"1f;ext=1\r\n".to_vec();
    assert_eq!(find(&buffer, b"\r\n"), Some(8));
    assert_eq!(chunk_length("1f;ext=1"), Some(31));
    assert_eq!(chunk_length("0"), Some(0));
    assert_eq!(chunk_length("zz"), None);
    buffer.drain(..10);
    assert!(buffer.is_empty());
}
