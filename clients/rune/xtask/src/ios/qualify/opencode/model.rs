//! The loopback OpenAI-compatible SSE model used by the native journey.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{Value, json};

use super::{Call, MODEL, OPENCODE_MARKER};

/// A loopback OpenAI-compatible SSE model: deterministic echo, no keys,
/// no outbound network and no production state.
pub(super) struct Stub {
    pub(super) base_url: String,
    pub(super) calls: Arc<Mutex<Vec<Call>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Stub {
    pub(super) fn start() -> anyhow::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let kept_calls = Arc::clone(&calls);
        let kept_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("opencode-loopback-model".to_owned())
            .spawn(move || {
                while !kept_stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => handle(stream, &kept_calls),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            })?;
        Ok(Self {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            calls,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one loopback HTTP request with its deterministic SSE branches"
)]
fn handle(mut stream: TcpStream, calls: &Arc<Mutex<Vec<Call>>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok((method, path, body)) = read_http(&stream) else {
        return;
    };
    let path = path.split('?').next().unwrap_or(&path);
    if method == "GET" && (path == "/v1/models" || path == "/models") {
        respond_json(
            &mut stream,
            &json!({"object": "list", "data": [{"id": MODEL, "object": "model", "owned_by": "local-stub"}]}),
        );
        return;
    }
    if method != "POST" || !matches!(path, "/v1/chat/completions" | "/chat/completions") {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body) else {
        let _ = stream.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    };
    let prompt = prompt(&body);
    let prompt = if prompt.is_empty() {
        "(empty prompt)".to_owned()
    } else {
        prompt
    };
    let model = body["model"].as_str().unwrap_or(MODEL).to_owned();
    let reply = format!("{OPENCODE_MARKER} {prompt}");
    let hold = prompt.contains("HOLD_STREAM_FOR_STOP");
    let index = calls.lock().ok().map(|mut calls| {
        calls.push(Call {
            prompt: prompt.clone(),
            reply: reply.clone(),
            interrupted: false,
        });
        calls.len() - 1
    });
    if hold {
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
              Cache-Control: no-cache\r\nConnection: close\r\n\r\n",
        );
        let first = json!({
            "id": "chatcmpl-rune-ios", "object": "chat.completion.chunk", "created": 0,
            "model": model,
            "choices": [{"index": 0, "delta": {"role": "assistant",
                          "content": "SYNTHETIC-STUB-STREAMING-HOLD: waiting for Stop"},
                         "finish_reason": null}],
        });
        let _ = write!(stream, "data: {first}\n\n");
        for _ in 0..100 {
            thread::sleep(Duration::from_millis(100));
            if stream.write_all(b": keepalive\n\n").is_err() {
                if let (Some(index), Ok(mut calls)) = (index, calls.lock()) {
                    calls[index].interrupted = true;
                }
                return;
            }
        }
        let done = json!({
            "id": "chatcmpl-rune-ios", "object": "chat.completion.chunk", "created": 0,
            "model": model, "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
        });
        let _ = write!(stream, "data: {done}\n\ndata: [DONE]\n\n");
        return;
    }
    if body["stream"].as_bool() == Some(true) {
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
              Cache-Control: no-cache\r\nConnection: close\r\n\r\n",
        );
        for content in [format!("{OPENCODE_MARKER} "), prompt] {
            let chunk = json!({
                "id": "chatcmpl-rune-ios", "object": "chat.completion.chunk", "created": 0,
                "model": model,
                "choices": [{"index": 0, "delta": {"role": "assistant", "content": content},
                             "finish_reason": null}],
            });
            let _ = write!(stream, "data: {chunk}\n\n");
        }
        let done = json!({
            "id": "chatcmpl-rune-ios", "object": "chat.completion.chunk", "created": 0,
            "model": model, "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 8, "completion_tokens": 12, "total_tokens": 20},
        });
        let _ = write!(stream, "data: {done}\n\ndata: [DONE]\n\n");
    } else {
        respond_json(
            &mut stream,
            &json!({
                "id": "chatcmpl-rune-ios", "object": "chat.completion", "created": 0,
                "model": model,
                "choices": [{"index": 0, "message": {"role": "assistant", "content": reply},
                             "finish_reason": "stop"}],
            }),
        );
    }
    let _ = stream.shutdown(Shutdown::Write);
}

fn respond_json(stream: &mut TcpStream, value: &Value) {
    let body = value.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.shutdown(Shutdown::Write);
}

fn read_http(stream: &TcpStream) -> std::io::Result<(String, String, Vec<u8>)> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let method = words.next().unwrap_or_default().to_owned();
    let path = words.next().unwrap_or_default().to_owned();
    let mut length = 0usize;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok((method, path, body))
}

fn prompt(body: &Value) -> String {
    if let Some(messages) = body["messages"].as_array() {
        for message in messages.iter().rev() {
            if message["role"].as_str() != Some("user") {
                continue;
            }
            if let Some(text) = message["content"].as_str() {
                return text.to_owned();
            }
            if let Some(parts) = message["content"].as_array() {
                let text: Vec<&str> = parts
                    .iter()
                    .filter_map(|part| part["text"].as_str())
                    .collect();
                if !text.is_empty() {
                    return text.join("\n");
                }
            }
        }
    }
    body["input"].as_str().unwrap_or_default().to_owned()
}
