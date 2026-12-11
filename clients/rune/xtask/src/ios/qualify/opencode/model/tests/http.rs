//! Exercise the fixture over TCP as the `OpenCode` model client uses it.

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
