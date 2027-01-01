//! What a creator's program writes that is no line of the contract, and one
//! that reads nothing.

use std::io::Read as _;
use std::time::{Duration, Instant};

use phux_resource::creator::MAX_LINE_BYTES;
use serde_json::json;

use super::{announce, list_done, named, register, words};
use crate::client::Client;
use crate::door::Door;
use crate::life::session;
use crate::server::Server;

#[test]
fn a_line_too_long_ends_the_connection() {
    let server = Server::new();
    let mut door = Door::open(&server.socket());
    let mut bytes = vec![b'x'; MAX_LINE_BYTES + 1];
    bytes[0] = b'{';
    door.send_bytes(&bytes).unwrap();
    let refused = door.until_type("creator_refused");
    let why = words(&refused);
    assert!(why.contains(&MAX_LINE_BYTES.to_string()), "{refused}");
    let ended = door.read_line();
    let kind = ended.as_ref().err().map(std::io::Error::kind);
    // A timeout is `WouldBlock` on this runtime, and is not the server closing.
    assert!(
        !matches!(
            kind,
            Some(std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)
        ),
        "the connection stays open: {kind:?}"
    );
    assert!(ended.is_err(), "the connection stays open");
}

#[test]
fn half_a_line_and_silence_is_not_a_message() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _ = session(&mut client, "work");
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let _ready = door.until_type("creator_ready");
    door.send_bytes(b"{\"type\":\"not_a_message\"").unwrap();
    let mut other = Door::open(&server.socket());
    other.send_line(&register("acme.other", None));
    assert_eq!(other.until_type("creator_ready")["type"], "creator_ready");
    assert!(door.is_quiet(), "silence was taken as a line");
    door.send_bytes(b"}\n").unwrap();
    let answer = door.until_type("unsupported");
    assert_eq!(answer["what"], "not_a_message");
}

#[test]
fn a_megabyte_without_a_line_end_does_not_stick() {
    let server = Server::new();
    let mut garbage = Door::open(&server.socket());
    let mut bytes = vec![0xff; 1024 * 1024];
    bytes[0] = b'{';
    garbage.send_bytes(&bytes).unwrap();
    let mut client = Client::new(&server.socket());
    let _ = session(&mut client, "work");
    let mut other = Door::open(&server.socket());
    other.send_line(&register("acme.other", None));
    assert_eq!(other.until_type("creator_ready")["type"], "creator_ready");
    assert!(
        garbage.is_quiet(),
        "garbage without a line end was a message"
    );
    drop(garbage);
    let mut after = Door::open(&server.socket());
    after.send_line(&register("acme.after", None));
    assert_eq!(after.until_type("creator_ready")["type"], "creator_ready");
}

#[test]
fn a_program_that_never_reads_is_let_go() {
    let server = Server::new();
    let mut mute = Door::open(&server.socket());
    mute.send_line(&register("acme.mute", None));
    let mut client = Client::new(&server.socket());
    let _ = session(&mut client, "work");
    let mut other = Door::open(&server.socket());
    other.send_line(&register("acme.other", None));
    let ready = other.until_type("creator_ready");
    other.send_line(&announce(&ready, "r-1", "Other", "work"));
    other.send_line(&list_done(&ready));
    client.until("the other block", |client| named(client, "Other").is_some());

    // A timeout is `WouldBlock` here, not success. The server lets go when
    // what waits to be written no longer fits, which takes more than one burst:
    // a Mac's socket holds 256 KiB each way, of lines not read yet and of answers.
    mute.stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    // Now, for a Mac sets nothing on one that was let go.
    mute.stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut sent = 0;
    for n in 0..40_000 {
        let line = format!("{{\"type\":\"nope\",\"n\":{n}}}\n");
        if mute.send_bytes(line.as_bytes()).is_err() {
            break;
        }
        sent += 1;
    }
    let mut buf = [0; 1024];
    let end = Instant::now() + Duration::from_secs(10);
    let mut let_go = false;
    while Instant::now() < end {
        match mute.stream.read(&mut buf) {
            Ok(0) => {
                let_go = true;
                break;
            }
            Ok(_) => {}
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                break;
            }
            Err(_) => {
                let_go = true;
                break;
            }
        }
    }
    assert!(
        let_go,
        "sent {sent} lines and the server kept a program that never reads"
    );
    let mut after = Door::open(&server.socket());
    after.send_line(&register("acme.after", None));
    assert_eq!(after.until_type("creator_ready")["type"], "creator_ready");
}

#[test]
fn a_line_that_is_not_utf8_is_a_bad_line() {
    let server = Server::new();
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    door.send_bytes(b"{\"type\":\"ok\xff\"}\n").unwrap();
    let refused = door.message();
    assert_eq!(refused["type"], "refused");
    let why = refused["why"].as_str().unwrap_or("");
    assert!(why.contains("line"), "{refused}");
    door.send_line(&json!({"type": "list_done", "generation": ready["generation"]}).to_string());
    assert!(door.is_quiet(), "a bad line ended the connection");
}
