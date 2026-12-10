//! The loopback OpenAI-compatible SSE model used by the native journey.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{Value, json};

use super::{
    Call, MODEL, QUESTION_HEADER, QUESTION_OPTION, QUESTION_PROMPT, QUESTION_REPLY, QUESTION_TEXT,
    STOP_PROMPT,
};
use crate::ios::qualify::reports::OPENCODE_MARKER;

/// The stable call id the question tool call carries.
pub(super) const QUESTION_CALL: &str = "call_rune_question";

/// How long one accepted connection may stall before the stub drops it.
const IO_TIMEOUT: Duration = Duration::from_secs(5);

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

/// What the model answers one request with.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    /// A deterministic echo of the prompt.
    Echo(String),
    /// One `question` tool call.
    Question,
    /// The distinct reply after the persisted answer.
    Answered,
    /// A first chunk, then keepalives the app's Stop can interrupt.
    Hold,
}

/// The request's last user text, as the app and service send it.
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

/// The answer the question tool already returned for this turn, if any.
fn answered(body: &Value) -> Option<String> {
    let messages = body["messages"].as_array()?;
    messages.iter().rev().find_map(|message| {
        if message["role"].as_str() != Some("tool")
            || message["tool_call_id"].as_str() != Some(QUESTION_CALL)
        {
            return None;
        }
        let content = message["content"].as_str()?;
        content
            .contains(QUESTION_OPTION)
            .then(|| QUESTION_OPTION.to_owned())
    })
}

/// Whether the request advertises the built-in question tool.
fn asks_questions(body: &Value) -> bool {
    body["tools"].as_array().is_some_and(|tools| {
        tools.iter().any(|tool| {
            tool["function"]["name"].as_str() == Some("question")
                || tool["name"].as_str() == Some("question")
        })
    })
}

/// The one answer this request gets. The question turn is answered once from
/// the tool result; the same last user prompt never calls the tool again.
fn answer(body: &Value) -> Answer {
    let prompt = prompt(body);
    if answered(body).is_some() {
        return Answer::Answered;
    }
    if prompt == QUESTION_PROMPT && asks_questions(body) {
        return Answer::Question;
    }
    if prompt == STOP_PROMPT {
        return Answer::Hold;
    }
    Answer::Echo(prompt)
}

fn question_call() -> Value {
    json!({
        "index": 0,
        "id": QUESTION_CALL,
        "type": "function",
        "function": {
            "name": "question",
            "arguments": json!({"questions": [{
                "header": QUESTION_HEADER,
                "question": QUESTION_TEXT,
                "options": [
                    {"label": QUESTION_OPTION, "description": "First token"},
                    {"label": "Spruce", "description": "Second token"},
                ],
            }]}).to_string(),
        },
    })
}

fn handle(mut stream: TcpStream, calls: &Arc<Mutex<Vec<Call>>>) {
    // The listener polls with `accept`, so it is nonblocking. Darwin accepted
    // sockets inherit that flag; a request can arrive just after the accept,
    // and then the first read returns WouldBlock and the stub drops the
    // connection with the request still unread (the client sees a reset).
    // Block, then bound both directions of the IO.
    if stream.set_nonblocking(false).is_err() {
        return;
    }
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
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
    let answer = answer(&body);
    let model = body["model"].as_str().unwrap_or(MODEL).to_owned();
    let (reply, question, selected) = match &answer {
        Answer::Echo(prompt) => (format!("{OPENCODE_MARKER} {prompt}"), false, None),
        Answer::Question => (String::new(), true, None),
        Answer::Answered => (
            QUESTION_REPLY.to_owned(),
            true,
            Some(QUESTION_OPTION.to_owned()),
        ),
        Answer::Hold => (String::new(), false, None),
    };
    let index = calls.lock().ok().map(|mut calls| {
        calls.push(Call {
            prompt: prompt.clone(),
            reply: reply.clone(),
            interrupted: false,
            question,
            answer: selected,
        });
        calls.len() - 1
    });
    if answer == Answer::Hold {
        hold(&mut stream, &model, index, calls);
        return;
    }
    if body["stream"].as_bool() == Some(true) {
        stream_sse(&mut stream, &model, &answer);
    } else {
        respond_json(&mut stream, &completion(&body, &answer));
    }
    let _ = stream.shutdown(Shutdown::Write);
}

fn hold(stream: &mut TcpStream, model: &str, index: Option<usize>, calls: &Arc<Mutex<Vec<Call>>>) {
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
}

/// The non-streaming completion for `answer`.
fn completion(body: &Value, answer: &Answer) -> Value {
    let model = body["model"].as_str().unwrap_or(MODEL);
    let message = match answer {
        Answer::Echo(prompt) => {
            json!({"role": "assistant", "content": format!("{OPENCODE_MARKER} {prompt}")})
        }
        Answer::Question => json!({
            "role": "assistant", "content": null, "tool_calls": [question_call()],
        }),
        Answer::Answered => json!({"role": "assistant", "content": QUESTION_REPLY}),
        Answer::Hold => {
            json!({"role": "assistant", "content": "SYNTHETIC-STUB-STREAMING-HOLD: waiting for Stop"})
        }
    };
    let finish = if *answer == Answer::Question {
        "tool_calls"
    } else {
        "stop"
    };
    json!({
        "id": "chatcmpl-rune-ios", "object": "chat.completion", "created": 0,
        "model": model,
        "choices": [{"index": 0, "message": message, "finish_reason": finish}],
    })
}

fn stream_sse(stream: &mut TcpStream, model: &str, answer: &Answer) {
    let delta = match answer {
        Answer::Echo(prompt) => json!({
            "role": "assistant", "content": format!("{OPENCODE_MARKER} {prompt}"),
        }),
        Answer::Question => json!({
            "role": "assistant", "tool_calls": [question_call()],
        }),
        Answer::Answered => json!({"role": "assistant", "content": QUESTION_REPLY}),
        Answer::Hold => json!({
            "role": "assistant",
            "content": "SYNTHETIC-STUB-STREAMING-HOLD: waiting for Stop",
        }),
    };
    let chunk = json!({
        "id": "chatcmpl-rune-ios", "object": "chat.completion.chunk", "created": 0,
        "model": model, "choices": [{"index": 0, "delta": delta, "finish_reason": null}],
    });
    let finish = if *answer == Answer::Question {
        "tool_calls"
    } else {
        "stop"
    };
    let done = json!({
        "id": "chatcmpl-rune-ios", "object": "chat.completion.chunk", "created": 0,
        "model": model, "choices": [{"index": 0, "delta": {}, "finish_reason": finish}],
        "usage": {"prompt_tokens": 8, "completion_tokens": 12, "total_tokens": 20},
    });
    // This reply is finite (unlike `hold`): its final SSE event and HTTP
    // length, not the timing or shape of TCP teardown, delimit the body.
    let body = format!("data: {chunk}\n\ndata: {done}\n\ndata: [DONE]\n\n");
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
         Cache-Control: no-cache\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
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

#[cfg(test)]
mod tests {
    use std::net::TcpStream;
    use std::time::Duration;

    use super::*;

    fn connect(stub: &Stub) -> TcpStream {
        let address = stub
            .base_url
            .strip_prefix("http://")
            .and_then(|url| url.strip_suffix("/v1"))
            .unwrap();
        let stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
    }

    fn send(stream: &mut TcpStream, stub: &Stub, body: &Value) {
        let address = stub
            .base_url
            .strip_prefix("http://")
            .and_then(|url| url.strip_suffix("/v1"))
            .unwrap();
        let body = body.to_string();
        let request = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: {address}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
    }

    fn post(stub: &Stub, body: &Value) -> String {
        let mut stream = connect(stub);
        send(&mut stream, stub, body);
        let (version, status, reply) = read_http(&stream).unwrap();
        assert_eq!((version.as_str(), status.as_str()), ("HTTP/1.1", "200"));
        let reply = String::from_utf8(reply).unwrap();
        assert!(reply.ends_with("data: [DONE]\n\n"), "{reply}");
        reply
    }

    fn request(prompt: &str, tools: bool) -> Value {
        json!({
            "model": MODEL,
            "stream": true,
            "tools": if tools {
                vec![json!({"type": "function", "function": {"name": "question"}})]
            } else {
                Vec::<Value>::new()
            },
            "messages": [{"role": "user", "content": prompt}],
        })
    }

    #[test]
    fn the_question_prompt_asks_once_and_its_answer_ends_the_turn() {
        let asked = request(QUESTION_PROMPT, true);
        assert_eq!(answer(&asked), Answer::Question);
        let call = question_call();
        assert_eq!(call["id"], QUESTION_CALL);
        assert_eq!(call["function"]["name"], "question");
        let args: Value =
            serde_json::from_str(call["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(args["questions"][0]["header"], QUESTION_HEADER);
        assert_eq!(args["questions"][0]["question"], QUESTION_TEXT);
        assert_eq!(args["questions"][0]["options"][0]["label"], QUESTION_OPTION);

        let mut answered = asked;
        answered["messages"].as_array_mut().unwrap().extend([
            json!({"role": "assistant", "content": null, "tool_calls": [call]}),
            json!({
                "role": "tool", "tool_call_id": QUESTION_CALL,
                "content": format!("User has answered your questions: \"{QUESTION_TEXT}\"=\"{QUESTION_OPTION}\"."),
            }),
        ]);
        assert_eq!(answer(&answered), Answer::Answered);
    }

    #[test]
    fn the_question_prompt_echoes_when_the_tool_is_not_advertised() {
        assert_eq!(
            answer(&request(QUESTION_PROMPT, false)),
            Answer::Echo(QUESTION_PROMPT.to_owned())
        );
    }

    #[test]
    fn only_the_hold_prompt_holds_and_other_prompts_echo() {
        let held = answer(&request(STOP_PROMPT, true));
        assert_eq!(held, Answer::Hold);
        assert_eq!(
            answer(&request("RUNE-IOS-OPENCODE-20261210", true)),
            Answer::Echo("RUNE-IOS-OPENCODE-20261210".to_owned())
        );
    }

    #[test]
    fn the_stub_streams_the_question_call_then_the_answered_turn() {
        let stub = Stub::start().unwrap();
        let asked = post(&stub, &request(QUESTION_PROMPT, true));
        assert!(asked.contains("\"tool_calls\""), "{asked}");
        assert!(asked.contains(QUESTION_CALL), "{asked}");
        assert!(
            asked.contains("\"finish_reason\":\"tool_calls\""),
            "{asked}"
        );
        assert!(asked.contains("[DONE]"), "{asked}");
        assert!(!asked.contains(QUESTION_REPLY), "{asked}");

        let mut continued = request(QUESTION_PROMPT, true);
        continued["messages"].as_array_mut().unwrap().extend([
            json!({"role": "assistant", "content": null, "tool_calls": [question_call()]}),
            json!({
                "role": "tool", "tool_call_id": QUESTION_CALL,
                "content": format!("User has answered your questions: \"{QUESTION_TEXT}\"=\"{QUESTION_OPTION}\"."),
            }),
        ]);
        let answered = post(&stub, &continued);
        assert!(answered.contains(QUESTION_REPLY), "{answered}");
        assert!(!answered.contains(QUESTION_CALL), "{answered}");

        let calls = stub.calls.lock().unwrap();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert!(calls[0].question && calls[0].answer.is_none(), "{calls:?}");
        assert_eq!(calls[1].answer.as_deref(), Some(QUESTION_OPTION));
        assert_eq!(calls[1].reply, QUESTION_REPLY);
    }

    #[test]
    fn a_request_that_arrives_after_the_accept_still_gets_an_answer() {
        // The accept and the request race: a client that connects before it
        // sends is normal (the app's HTTP client dials, then writes). Darwin
        // accepted sockets inherit the listener's O_NONBLOCK, so the stub must
        // restore blocking IO before it reads.
        let stub = Stub::start().unwrap();
        let mut stream = connect(&stub);
        thread::sleep(Duration::from_millis(100));
        send(&mut stream, &stub, &request("RUNE-IOS-LATE-REQUEST", false));
        let (version, status, reply) = read_http(&stream).unwrap();
        assert_eq!((version.as_str(), status.as_str()), ("HTTP/1.1", "200"));
        assert!(
            String::from_utf8(reply)
                .unwrap()
                .contains("RUNE-IOS-LATE-REQUEST")
        );
    }

    #[test]
    fn a_tool_reply_for_another_call_id_is_not_the_answer() {
        let mut body = request(QUESTION_PROMPT, true);
        body["messages"].as_array_mut().unwrap().push(json!({
            "role": "tool", "tool_call_id": "call_other",
            "content": format!("User has answered your questions: \"{QUESTION_TEXT}\"=\"{QUESTION_OPTION}\"."),
        }));
        assert_eq!(answer(&body), Answer::Question);
    }
}
