//! The service's own `/api/event` stream, dechunked from before the app launches.

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use serde_json::Value;

/// Most events kept from the service's stream; the journey needs a handful.
const FRAME_LIMIT: usize = 4096;

#[derive(Default)]
struct State {
    frames: Vec<Value>,
    done: bool,
}

/// The service's `/api/event` stream, read from before the app launches.
pub(super) struct Capture {
    state: Arc<(Mutex<State>, Condvar)>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Capture {
    pub(super) fn start(url: &str, password: &str) -> Result<Self> {
        let address = url
            .strip_prefix("http://")
            .context("the OpenCode service is not loopback HTTP")?
            .to_owned();
        let auth = basic(password);
        let state = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let kept_state = Arc::clone(&state);
        let kept_stop = Arc::clone(&stop);
        let join = thread::Builder::new()
            .name("opencode-events".to_owned())
            .spawn(move || {
                read_events(&address, &auth, &kept_state, &kept_stop);
                if let Ok(mut guard) = kept_state.0.lock() {
                    guard.done = true;
                }
                kept_state.1.notify_all();
            })?;
        Ok(Self {
            state,
            stop,
            join: Some(join),
        })
    }

    /// Wait until an already-captured or arriving frame matches `predicate`,
    /// returning `None` if the stream ends or `timeout` elapses first.
    pub(super) fn wait_for(
        &self,
        timeout: Duration,
        mut predicate: impl FnMut(&Value) -> bool,
    ) -> Option<Value> {
        let deadline = Instant::now() + timeout;
        let mut guard = self.state.0.lock().ok()?;
        loop {
            if let Some(found) = guard.frames.iter().find(|frame| predicate(frame)) {
                return Some(found.clone());
            }
            if guard.done {
                return None;
            }
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|duration| !duration.is_zero())?;
            let (next, _) = self.state.1.wait_timeout(guard, remaining).ok()?;
            guard = next;
        }
    }

    pub(super) fn finish(mut self) -> Vec<Value> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        self.state
            .0
            .lock()
            .map_or_else(|_| Vec::new(), |guard| guard.frames.clone())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// HTTP Basic with the service's own user name.
fn basic(password: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let raw = format!("opencode:{password}");
    let mut out = String::with_capacity(raw.len().div_ceil(3) * 4);
    for chunk in raw.as_bytes().chunks(3) {
        let mut bits = u32::from(chunk[0]) << 16;
        if let Some(second) = chunk.get(1) {
            bits |= u32::from(*second) << 8;
        }
        if let Some(third) = chunk.get(2) {
            bits |= u32::from(*third);
        }
        for (at, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if at <= chunk.len() {
                out.push(char::from(TABLE[((bits >> shift) & 0x3f) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Read the service's SSE stream, dechunk it, and keep the JSON frames.
fn read_events(address: &str, auth: &str, state: &(Mutex<State>, Condvar), stop: &AtomicBool) {
    let Ok(mut stream) = TcpStream::connect(address) else {
        return;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let request = format!(
        "GET /api/event HTTP/1.1\r\nHost: {address}\r\nAccept: text/event-stream\r\n\
         Authorization: Basic {auth}\r\nConnection: keep-alive\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return;
    }
    let mut buffer = Vec::new();
    if !read_headers(&mut stream, &mut buffer, stop) {
        return;
    }
    let mut data = Vec::new();
    let mut text = String::new();
    let deadline = Instant::now() + Duration::from_secs(180);
    while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
        let Some(size) = chunk_size(&mut stream, &mut buffer, stop) else {
            break;
        };
        if size == 0 {
            break;
        }
        if !take(&mut stream, &mut buffer, size + 2, stop) {
            break;
        }
        data.extend_from_slice(&buffer[..size]);
        buffer.drain(..size + 2);
        while let Some(end) = find(&data, b"\n\n") {
            let bytes: Vec<u8> = data.drain(..end).collect();
            text.push_str(&String::from_utf8_lossy(&bytes));
            data.drain(..2);
            if let Some(frame) = frame(&text)
                && let Ok(mut guard) = state.0.lock()
                && guard.frames.len() < FRAME_LIMIT
            {
                guard.frames.push(frame);
                state.1.notify_all();
            }
            text.clear();
        }
    }
}

fn frame(block: &str) -> Option<Value> {
    let data: Vec<&str> = block
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|line| line.strip_prefix(' ').unwrap_or(line))
        .collect();
    if data.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_str(&data.join("\n")).ok()?;
    (value["type"].as_str().is_some_and(|ty| !ty.is_empty())).then_some(value)
}

fn read_headers(stream: &mut TcpStream, buffer: &mut Vec<u8>, stop: &AtomicBool) -> bool {
    loop {
        if let Some(end) = find(buffer, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..end]).to_ascii_lowercase();
            buffer.drain(..end + 4);
            return head.starts_with("http/1.1 200") && head.contains("text/event-stream");
        }
        if !more(stream, buffer, stop) {
            return false;
        }
    }
}

/// One chunk's length, without its extensions.
fn chunk_length(line: &str) -> Option<usize> {
    usize::from_str_radix(line.split(';').next()?.trim(), 16).ok()
}

fn chunk_size(stream: &mut TcpStream, buffer: &mut Vec<u8>, stop: &AtomicBool) -> Option<usize> {
    loop {
        if let Some(end) = find(buffer, b"\r\n") {
            let size = {
                let line = String::from_utf8_lossy(&buffer[..end]);
                chunk_length(&line)
            };
            buffer.drain(..end + 2);
            return size;
        }
        if !more(stream, buffer, stop) {
            return None;
        }
    }
}

fn take(stream: &mut TcpStream, buffer: &mut Vec<u8>, len: usize, stop: &AtomicBool) -> bool {
    while buffer.len() < len {
        if !more(stream, buffer, stop) {
            return false;
        }
    }
    true
}

fn more(stream: &mut TcpStream, buffer: &mut Vec<u8>, stop: &AtomicBool) -> bool {
    let mut chunk = [0u8; 4096];
    loop {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return false,
            Ok(count) => {
                buffer.extend_from_slice(&chunk[..count]);
                return true;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return false,
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn the_capture_dechunks_the_service_event_stream() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let body = concat!(
                "data: {\"type\":\"form.created\",\"data\":{}}\n\n",
                "data: {\"type\":\"form.replied\",\"data\":{}}\n\n",
            );
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                 Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
                body.len()
            )
            .unwrap();
        });
        let capture = Capture::start(&format!("http://127.0.0.1:{port}"), "pw").unwrap();
        thread::sleep(Duration::from_millis(300));
        let frames = capture.finish();
        server.join().unwrap();
        assert_eq!(frames.len(), 2, "{frames:?}");
        assert_eq!(frames[0]["type"], "form.created");
        assert_eq!(frames[1]["type"], "form.replied");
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
}
