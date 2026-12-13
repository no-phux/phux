//! Exercise the fixture over TCP as the `OpenCode` model client uses it.

use std::time::Instant;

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

/// The finite replies' arrival and completion: the request was fully read
/// before the answer began, and completion follows the whole local write.
#[test]
fn finite_streamed_and_json_replies_record_arrival_then_completion() {
    let stub = Stub::start().unwrap();
    let _ = post(&stub, &request("RUNE-IOS-OPENCODE-20261210", false));
    let mut json_body = request("RUNE-IOS-OPENCODE-20261210", false);
    json_body["stream"] = json!(false);
    let mut stream = connect(&stub);
    send(&mut stream, &stub, &json_body);
    let (_, status, reply) = read_http(&stream).unwrap();
    assert_eq!(status, "200");
    assert!(String::from_utf8(reply).unwrap().contains(OPENCODE_MARKER));

    let deadline = Instant::now() + Duration::from_secs(3);
    let calls = loop {
        let calls = stub.calls.lock().unwrap().clone();
        if calls.len() == 2 && calls.iter().all(|call| call.responded_unix_ms.is_some()) {
            break calls;
        }
        assert!(
            Instant::now() < deadline,
            "response completion was never recorded: {calls:?}"
        );
        thread::sleep(Duration::from_millis(10));
    };
    for call in calls {
        assert!(call.received_unix_ms > 0, "{call:?}");
        let responded = call.responded_unix_ms.expect("a completed local response");
        assert!(responded >= call.received_unix_ms, "{call:?}");
    }
}

#[test]
fn an_interrupted_hold_records_no_response_completion() {
    let stub = Stub::start().unwrap();
    let mut stream = connect(&stub);
    send(&mut stream, &stub, &request(STOP_PROMPT, false));
    let mut first = [0u8; 4096];
    let read = stream.read(&mut first).unwrap();
    assert!(read > 0, "the held stream sent no first chunk");
    drop(stream);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let calls = stub.calls.lock().unwrap();
        let observed = calls
            .first()
            .is_some_and(|call| call.interrupted || call.responded_unix_ms.is_some());
        if observed {
            let call = &calls[0];
            assert!(
                call.interrupted,
                "the closed peer is not an interruption: {call:?}"
            );
            assert_eq!(
                call.responded_unix_ms, None,
                "an interrupted hold completed: {call:?}"
            );
            assert!(call.received_unix_ms > 0, "{call:?}");
            break;
        }
        drop(calls);
        assert!(
            Instant::now() < deadline,
            "the peer close was never observed by the held stream"
        );
        thread::sleep(Duration::from_millis(20));
    }
}
