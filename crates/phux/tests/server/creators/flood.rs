//! A program that tells more events than anybody wants to hear.

use std::io::Write as _;
use std::time::Duration;

use super::*;
use phux_protocol::v2::client::SendInput;
use phux_protocol::v2::{self as wire};

use crate::client::same;
use crate::looks::fresh;

const EVENTS: usize = 1_200;
/// What so many take: 400 at once, then 400 a second.
const AT_LEAST: Duration = Duration::from_secs(2);

fn noisy() -> String {
    let mut message: Value = serde_json::from_str(&register("acme.rooms", None)).unwrap();
    let room = &mut message["declaration"]["flavors"][0];
    room["events"] = json!([{"name": "rang", "need": {"verbs": ["observe"]}}]);
    room["input"] = json!(["text/plain"]);
    room["facts"]["controllable"] = json!(true);
    message.to_string()
}

fn typed(block: wire::BlockRef, request_id: u32) -> SendInput {
    SendInput {
        request_id,
        caller: None,
        operation: same(&fresh()),
        block,
        act: wire::Act::Program,
        input: wire::Opaque::new("text/plain", &b"typed"[..]),
        quiet_ms: None,
        for_reader: None,
        run: None,
        asked_by: None,
    }
}

/// Nobody's queue is filled, no event is lost, and it can be typed into and
/// ended meanwhile.
#[test]
fn a_program_that_floods_waits_and_still_hears() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _work = session(&mut client, "work");
    let mut door = Door::open(&server.socket());
    door.send_line(&noisy());
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "r-81", "Bells", "work"));
    let announced = door.until_type("block_announced");
    door.send_line(&list_done(&ready));
    client.until("the room", |client| named(client, "Bells").is_some());
    let key = named(&client, "Bells").unwrap().key;

    let about = |kind: &str| {
        json!({
            "type": kind,
            "block": block_id(&announced),
            "run": announced["answer"]["ok"]["new"]["run"],
            "generation": ready["generation"],
        })
    };
    let mut rang = about("block_event");
    rang["name"] = json!("rang");
    rang["body"] = json!({"format": "text/plain", "bytes": ""});
    let mut ended = about("block_ended");
    ended["outcome"] = json!({"exited": {"code": 0}});
    let mut says = door.stream.try_clone().unwrap();
    let begun = Instant::now();
    let flood = std::thread::spawn(move || {
        let all = format!("{rang}\n").repeat(EVENTS) + &format!("{ended}\n");
        says.write_all(all.as_bytes())
    });

    client.until("the first bell", |client| !client.said.is_empty());
    let block = wire::BlockRef {
        host: same(&client.host),
        block: same(&key),
    };
    client.send(typed(block, 7_000));
    let input = door.until_type("block_input");
    assert_eq!(input["block"], key.to_string(), "{input}");
    assert!(
        begun.elapsed() < AT_LEAST,
        "it came in the middle of the bells"
    );
    client.until("its end", |client| {
        let room = named(client, "Bells").and_then(|room| room.run.as_ref());
        room.is_none_or(|run| run.state != RunState::Running)
    });
    flood.join().unwrap().unwrap();
    assert_eq!(client.said.len(), EVENTS, "none is lost");
    assert!(begun.elapsed() >= AT_LEAST, "they were kept to their pace");
}
