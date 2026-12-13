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

/// Why the service's `/api/event` stream stopped being read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Disposition {
    /// The reader has not finished and classified its exit yet.
    #[default]
    Running,
    /// `finish_with_status` stopped the capture.
    Stopped,
    /// The service closed the connection or ended the last HTTP chunk.
    Eof,
    /// The capture's own 180-second read cap elapsed.
    Deadline,
    /// The response was not a 200 event stream.
    BadHeaders,
    /// A chunk-size line was not hexadecimal.
    InvalidChunk,
    /// The socket failed outside the poll timeouts.
    IoError,
}

/// Payload-free timing and outcome of the one `/api/event` capture.
#[derive(Clone, Debug, serde::Serialize)]
pub(super) struct Status {
    pub schema: u32,
    pub disposition: Disposition,
    pub started_unix_ms: u64,
    pub ended_unix_ms: u64,
    pub last_byte_unix_ms: Option<u64>,
    pub bytes_read: u64,
    pub chunks_read: u64,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            schema: 1,
            disposition: Disposition::Running,
            started_unix_ms: 0,
            ended_unix_ms: 0,
            last_byte_unix_ms: None,
            bytes_read: 0,
            chunks_read: 0,
        }
    }
}

#[derive(Default)]
struct State {
    frames: Vec<Value>,
    done: bool,
    status: Status,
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
                let status = read_events(&address, &auth, &kept_state, &kept_stop);
                if let Ok(mut guard) = kept_state.0.lock() {
                    guard.status = status;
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

    pub(super) fn finish(self) -> Vec<Value> {
        self.finish_with_status().0
    }

    /// Stop the reader, join it, then return the frames and its final status.
    pub(super) fn finish_with_status(mut self) -> (Vec<Value>, Status) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        self.state.0.lock().map_or_else(
            |_| (Vec::new(), Status::default()),
            |guard| (guard.frames.clone(), guard.status.clone()),
        )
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
fn read_events(
    address: &str,
    auth: &str,
    state: &(Mutex<State>, Condvar),
    stop: &AtomicBool,
) -> Status {
    let mut status = Status {
        started_unix_ms: super::now_unix_ms(),
        ..Status::default()
    };
    let mut stream = match connect_event_stream(address, auth) {
        Ok(stream) => stream,
        Err(disposition) => {
            status.disposition = disposition;
            return ended(status);
        }
    };
    let mut buffer = Vec::new();
    if let Err(disposition) = read_headers(&mut stream, &mut buffer, stop, &mut status) {
        status.disposition = disposition;
        return ended(status);
    }
    let mut data = Vec::new();
    let mut text = String::new();
    let deadline = Instant::now() + Duration::from_secs(180);
    while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
        let size = match chunk_size(&mut stream, &mut buffer, stop, &mut status) {
            Ok(size) => size,
            Err(disposition) => {
                status.disposition = disposition;
                return ended(status);
            }
        };
        if size == 0 {
            status.disposition = Disposition::Eof;
            return ended(status);
        }
        if let Err(disposition) = take(&mut stream, &mut buffer, size + 2, stop, &mut status) {
            status.disposition = disposition;
            return ended(status);
        }
        status.chunks_read += 1;
        data.extend_from_slice(&buffer[..size]);
        buffer.drain(..size + 2);
        drain_frames(&mut data, &mut text, state);
    }
    status.disposition = if stop.load(Ordering::Relaxed) {
        Disposition::Stopped
    } else {
        Disposition::Deadline
    };
    ended(status)
}

/// Connect the event stream and send its one authenticated GET.
fn connect_event_stream(address: &str, auth: &str) -> Result<TcpStream, Disposition> {
    let mut stream = TcpStream::connect(address).map_err(|_| Disposition::IoError)?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let request = format!(
        "GET /api/event HTTP/1.1\r\nHost: {address}\r\nAccept: text/event-stream\r\n\
         Authorization: Basic {auth}\r\nConnection: keep-alive\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|_| Disposition::IoError)?;
    Ok(stream)
}

/// Move each complete `\n\n` block out of `data`, keeping its JSON event.
fn drain_frames(data: &mut Vec<u8>, text: &mut String, state: &(Mutex<State>, Condvar)) {
    while let Some(end) = find(data, b"\n\n") {
        let bytes: Vec<u8> = data.drain(..end).collect();
        text.push_str(&String::from_utf8_lossy(&bytes));
        data.drain(..2);
        if let Some(frame) = frame(text)
            && let Ok(mut guard) = state.0.lock()
            && guard.frames.len() < FRAME_LIMIT
        {
            guard.frames.push(frame);
            state.1.notify_all();
        }
        text.clear();
    }
}

/// Stamp the one capture attempt's end, whichever way it ended.
fn ended(mut status: Status) -> Status {
    status.ended_unix_ms = super::now_unix_ms();
    status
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

fn read_headers(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
    stop: &AtomicBool,
    status: &mut Status,
) -> Result<(), Disposition> {
    loop {
        if let Some(end) = find(buffer, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..end]).to_ascii_lowercase();
            buffer.drain(..end + 4);
            let sse = head.starts_with("http/1.1 200") && head.contains("text/event-stream");
            return if sse {
                Ok(())
            } else {
                Err(Disposition::BadHeaders)
            };
        }
        more(stream, buffer, stop, status)?;
    }
}

/// One chunk's length, without its extensions.
fn chunk_length(line: &str) -> Option<usize> {
    usize::from_str_radix(line.split(';').next()?.trim(), 16).ok()
}

fn chunk_size(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
    stop: &AtomicBool,
    status: &mut Status,
) -> Result<usize, Disposition> {
    loop {
        if let Some(end) = find(buffer, b"\r\n") {
            let size = {
                let line = String::from_utf8_lossy(&buffer[..end]);
                chunk_length(&line)
            };
            buffer.drain(..end + 2);
            return size.ok_or(Disposition::InvalidChunk);
        }
        more(stream, buffer, stop, status)?;
    }
}

fn take(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
    len: usize,
    stop: &AtomicBool,
    status: &mut Status,
) -> Result<(), Disposition> {
    while buffer.len() < len {
        more(stream, buffer, stop, status)?;
    }
    Ok(())
}

/// Read more bytes, counting every raw read (heartbeats included).
fn more(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
    stop: &AtomicBool,
    status: &mut Status,
) -> Result<(), Disposition> {
    let mut chunk = [0u8; 4096];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Disposition::Stopped);
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(Disposition::Eof),
            Ok(count) => {
                buffer.extend_from_slice(&chunk[..count]);
                status.bytes_read += u64::try_from(count).unwrap_or(0);
                status.last_byte_unix_ms = Some(super::now_unix_ms());
                return Ok(());
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(Disposition::IoError),
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests;
