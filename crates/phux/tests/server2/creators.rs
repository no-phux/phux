//! A program of its own, on the real 2.0 socket.

use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use phux_core::block::{Block, BlockKey, RunState};
use phux_resource::creator::MAX_LINE_BYTES;
use serde_json::{Value, json};

use crate::client::Client;
use crate::life::session;
use crate::page::{look, pixels};
use crate::server::{SOON, Server, until};

pub fn declaration(name: &str) -> Value {
    let facts = json!({
        "placeable": true, "needs_binding": false, "can_be_bound_to": false,
        "can_run_again": false, "controllable": false, "ends_with": "itself",
        "holds_server": false, "converses": true,
    });
    json!({
        "name": name, "version": "1", "contract": 1,
        "flavors": [{
            "name": "room", "title": "Room", "options_format": "acme.none/1",
            "outputs": [{
                "name": "log", "delivery": "log", "formats": ["text/plain"],
                "watch": {"verbs": ["observe"]},
            }],
            "facts": facts,
        }],
    })
}

pub fn register(name: &str, proof: Option<&str>) -> String {
    let mut message = json!({"type": "creator_register", "declaration": declaration(name)});
    if let Some(proof) = proof {
        message["proof"] = json!(proof);
    }
    message.to_string()
}

fn announce(ready: &Value, external: &str, name: &str, session: &str) -> String {
    json!({
        "type": "block_announce",
        "generation": ready["generation"],
        "announce": {
            "external": external, "flavor": "room", "name": name, "session": session,
        },
    })
    .to_string()
}

fn list_done(ready: &Value) -> String {
    json!({"type": "list_done", "generation": ready["generation"]}).to_string()
}

fn words(message: &Value) -> String {
    let Some(why) = message["why"].as_array() else {
        return String::new();
    };
    why.iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn named<'a>(client: &'a Client, name: &str) -> Option<&'a Block> {
    let view = client.mirror.view()?;
    view.blocks()
        .find(|block| block.name.as_deref() == Some(name))
}

struct Door {
    stream: UnixStream,
    pending: Vec<u8>,
}

impl Door {
    fn open(socket: &Path) -> Self {
        let stream = until("a server", || UnixStream::connect(socket).ok());
        stream.set_read_timeout(Some(SOON)).unwrap();
        stream.set_write_timeout(Some(SOON)).unwrap();
        Self {
            stream,
            pending: Vec::new(),
        }
    }

    fn send_bytes(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.stream.write_all(bytes)
    }

    fn send_line(&mut self, line: &str) {
        self.send_bytes(line.as_bytes()).unwrap();
        self.send_bytes(b"\n").unwrap();
    }

    fn read_line(&mut self) -> std::io::Result<Vec<u8>> {
        loop {
            if let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<_> = self.pending.drain(..=end).collect();
                return Ok(line);
            }
            let mut buf = [0; 8192];
            let n = self.stream.read(&mut buf)?;
            if n == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
            }
            self.pending.extend_from_slice(&buf[..n]);
        }
    }

    fn message(&mut self) -> Value {
        let line = self.read_line().expect("a line");
        let line = String::from_utf8_lossy(&line);
        serde_json::from_str(line.trim_end()).unwrap_or_else(|error| panic!("{error}: {line}"))
    }

    fn until_type(&mut self, what: &str) -> Value {
        let end = Instant::now() + SOON;
        loop {
            assert!(Instant::now() < end, "never heard {what}");
            let message = self.message();
            if message["type"] == what {
                return message;
            }
        }
    }

    /// Nothing complete has arrived. Call it after other work, not as a wait.
    fn is_quiet(&mut self) -> bool {
        if self.pending.contains(&b'\n') {
            return false;
        }
        self.stream.set_nonblocking(true).unwrap();
        let mut buf = [0; 64];
        let read = self.stream.read(&mut buf);
        self.stream.set_nonblocking(false).unwrap();
        self.stream.set_read_timeout(Some(SOON)).unwrap();
        match read {
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => true,
            Ok(0) => false,
            Ok(n) => {
                self.pending.extend_from_slice(&buf[..n]);
                !self.pending.contains(&b'\n')
            }
            Err(error) => panic!("{error}"),
        }
    }
}

fn block_id(announced: &Value) -> String {
    let known = announced["answer"]["ok"]["new"]
        .as_object()
        .or_else(|| announced["answer"]["ok"]["known"].as_object())
        .expect("announced");
    known["block"]["block"].as_str().unwrap().to_owned()
}

#[test]
fn a_program_registers_announces_and_comes_back() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _work = session(&mut client, "work");
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    let proof = ready["proof"].as_str().unwrap().to_owned();
    assert!(
        !proof.is_empty(),
        "a proof is said in words the program can keep"
    );
    door.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    let announced = door.until_type("block_announced");
    let id = block_id(&announced);
    let run = announced["answer"]["ok"]["new"]["run"].as_u64().unwrap();
    let output = json!({
        "type": "block_output",
        "block": id,
        "run": run,
        "generation": ready["generation"],
        "output": "log",
        "item": {"record": {"kind": "said", "source_seq": 1, "body": "U2hhbGwgd2Ugc2hpcD8="}},
    });
    door.send_line(&output.to_string());
    door.send_line(&list_done(&ready));
    client.until("the room", |client| named(client, "Release plan").is_some());
    let key = named(&client, "Release plan").unwrap().key;
    assert_eq!(key.to_string(), id);

    drop(door);
    let mut back = Door::open(&server.socket());
    back.send_line(&register("acme.rooms", Some(&proof)));
    let again = back.until_type("creator_ready");
    assert_ne!(again["generation"], ready["generation"]);
    assert_eq!(again["proof"], proof);
    let runs = again["runs"].as_array().unwrap();
    assert!(runs.iter().any(|run| run["external"] == "r-81"));
    back.send_line(&announce(&again, "r-81", "Release plan, week 52", "work"));
    let known = back.until_type("block_announced");
    assert_eq!(block_id(&known), id);
    back.send_line(&list_done(&again));
    client.until("the same room", |client| {
        named(client, "Release plan, week 52").is_some_and(|block| block.key == key)
    });
}

/// While a program is away its blocks say so, and when it is back with the same
/// runs they no longer do.
#[test]
fn a_block_is_there_again_when_its_program_is() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _work = session(&mut client, "work");
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    let proof = ready["proof"].as_str().unwrap().to_owned();
    door.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    let announced = door.until_type("block_announced");
    door.send_line(&list_done(&ready));
    let key = block_id(&announced).parse().unwrap();
    let is_down = |client: &Client| is_down(client, key);
    client.until("the room", |client| is_down(client) == Some(false));
    drop(door);
    client.until("its program is away", |client| {
        is_down(client) == Some(true)
    });

    let mut back = Door::open(&server.socket());
    back.send_line(&register("acme.rooms", Some(&proof)));
    let again = back.until_type("creator_ready");
    back.send_line(&announce(&again, "r-81", "Release plan", "work"));
    let known = back.until_type("block_announced");
    assert_eq!(
        known["answer"]["ok"]["run"],
        announced["answer"]["ok"]["run"]
    );
    back.send_line(&list_done(&again));
    client.until("the room is there again", |client| {
        is_down(client) == Some(false)
    });
    drop(back);
    client.until("it is away once more", |client| {
        is_down(client) == Some(true)
    });

    // Without its proof it is another registration, and this one takes the room
    // only after it said what it has.
    let mut late = Door::open(&server.socket());
    late.send_line(&register("acme.rooms", None));
    let ready = late.until_type("creator_ready");
    late.send_line(&list_done(&ready));
    late.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    late.until_type("block_announced");
    client.until("the room was taken late", |client| {
        is_down(client) == Some(false)
    });
    drop(late);
    client.until("nobody has it", |client| is_down(client) == Some(true));

    // Back with nothing: the run is lost, which the block says itself.
    let mut empty = Door::open(&server.socket());
    let proof = ready["proof"].as_str();
    empty.send_line(&register("acme.rooms", proof));
    let ready = empty.until_type("creator_ready");
    empty.send_line(&list_done(&ready));
    client.until("the room was lost", |client| {
        let block = client.mirror.view().and_then(|view| view.block(key));
        let run = block.and_then(|block| block.run.as_ref());
        run.is_some_and(|run| run.state == RunState::Lost) && is_down(client) == Some(false)
    });
}

/// Whether nobody runs it now, once the client knows it.
fn is_down(client: &Client, key: BlockKey) -> Option<bool> {
    let live = client.mirror.view()?.live_of(key)?;
    Some(live.down.is_some())
}

/// Whoever looks may have resized it while the program was away.
#[test]
fn a_program_that_is_back_hears_the_size_of_its_block() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _work = session(&mut client, "work");
    let mut words = declaration("acme.rooms");
    let flavor = &mut words["flavors"][0];
    flavor["size"] = json!("pixels");
    flavor["outputs"][0] = json!({
        "name": "log", "delivery": "snapshot", "formats": ["image/png"],
        "watch": {"verbs": ["observe"]},
    });
    let register = |proof: &Value| {
        json!({"type": "creator_register", "declaration": words, "proof": proof}).to_string()
    };
    let mut door = Door::open(&server.socket());
    door.send_line(&register(&Value::Null));
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    door.until_type("block_announced");
    door.send_line(&list_done(&ready));
    client.until("the room", |client| named(client, "Release plan").is_some());
    let block = named(&client, "Release plan").unwrap().key;
    look(&mut client, block, "image/png", pixels(640, 480, 100));
    let told = door.until_type("block_resize");
    drop(door);

    let mut back = Door::open(&server.socket());
    back.send_line(&register(&ready["proof"]));
    let again = back.until_type("creator_ready");
    back.send_line(&announce(&again, "r-81", "Release plan", "work"));
    back.until_type("block_announced");
    back.send_line(&list_done(&again));
    assert_eq!(back.until_type("block_resize")["size"], told["size"]);
}

#[test]
fn a_name_is_refused_in_words_until_the_proof_is_given() {
    let server = Server::new();
    let mut reserved = Door::open(&server.socket());
    reserved.send_line(&register("phux.rooms", None));
    let refused = reserved.until_type("creator_refused");
    let why = words(&refused);
    assert!(why.contains("phux.rooms"), "{refused}");
    assert!(why.contains("reserved"), "{refused}");

    let mut built_in = Door::open(&server.socket());
    built_in.send_line(&register("phux.terminal", None));
    let refused = built_in.until_type("creator_refused");
    let why = words(&refused);
    assert!(why.contains("phux.terminal"), "{refused}");
    assert!(why.contains("built into this server"), "{refused}");

    let mut first = Door::open(&server.socket());
    first.send_line(&register("acme.rooms", None));
    let ready = first.until_type("creator_ready");
    let proof = ready["proof"].as_str().unwrap();

    let mut late = Door::open(&server.socket());
    late.send_line(&register("acme.rooms", None));
    let refused = late.until_type("creator_refused");
    assert_eq!(refused["code"], "name", "{refused}");
    let why = words(&refused);
    assert!(why.contains("proof"), "{refused}");
    assert!(!why.is_empty());

    let mut stolen = Door::open(&server.socket());
    stolen.send_line(&register("acme.rooms", Some("not-a-proof")));
    let refused = stolen.until_type("creator_refused");
    assert!(!words(&refused).is_empty(), "{refused}");

    let mut next = Door::open(&server.socket());
    next.send_line(&register("acme.rooms", Some(proof)));
    assert_eq!(next.until_type("creator_ready")["type"], "creator_ready");
    let replaced = first.until_type("creator_replaced");
    assert_eq!(replaced["type"], "creator_replaced");
}

#[test]
fn a_program_without_its_proof_registers_again_and_leaves_its_blocks() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let _work = session(&mut client, "work");
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    let proof = ready["proof"].as_str().unwrap().to_owned();
    door.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    let announced = door.until_type("block_announced");
    let id = block_id(&announced);
    let run = announced["answer"]["ok"]["new"]["run"].as_u64().unwrap();
    door.send_line(&list_done(&ready));
    client.until("the room", |client| named(client, "Release plan").is_some());
    let key = named(&client, "Release plan").unwrap().key;
    drop(door);

    // The first connection may still be counted for a moment. A refusal then
    // is that, not a lost proof locking the name.
    let end = Instant::now() + SOON;
    let (mut again, ready) = loop {
        assert!(Instant::now() < end, "never registered again");
        let mut next = Door::open(&server.socket());
        next.send_line(&register("acme.rooms", None));
        let message = next.message();
        if message["type"] == "creator_ready" {
            break (next, message);
        }
        assert_eq!(message["type"], "creator_refused", "{message}");
        assert_eq!(message["code"], "name", "{message}");
    };
    assert_ne!(ready["proof"], proof);
    let ended = json!({
        "type": "block_ended",
        "block": id,
        "run": run,
        "generation": ready["generation"],
        "outcome": {"exited": {"code": 0}},
    });
    again.send_line(&ended.to_string());
    let refused = again.until_type("refused");
    let why = refused["why"].as_str().unwrap_or("");
    assert!(why.contains("hold"), "{refused}");
    again.send_line(&list_done(&ready));
    again.send_line(&announce(&ready, "r-new", "Other", "work"));
    client.until("the other room", |client| named(client, "Other").is_some());
    let room = named(&client, "Release plan").expect("the old room");
    assert_eq!(room.key, key);
    assert!(
        room.run
            .as_ref()
            .is_some_and(|run| run.state == RunState::Running)
    );

    drop(again);
    let mut back = Door::open(&server.socket());
    back.send_line(&register("acme.rooms", Some(&proof)));
    let again = back.until_type("creator_ready");
    let runs = again["runs"].as_array().unwrap();
    assert!(runs.iter().any(|run| run["external"] == "r-81"));
}

#[test]
fn a_thirty_third_program_is_refused() {
    let server = Server::new();
    let mut held = Vec::new();
    for n in 1..=32 {
        let mut door = Door::open(&server.socket());
        door.send_line(&register(&format!("acme.n{n}"), None));
        assert_eq!(door.until_type("creator_ready")["type"], "creator_ready");
        held.push(door);
    }
    let mut extra = Door::open(&server.socket());
    extra.send_line(&register("acme.extra", None));
    let refused = extra.until_type("creator_refused");
    let why = words(&refused);
    assert!(why.contains("32"), "{refused}");
    assert!(!why.is_empty());
    drop(held);
}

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
    // what waits to be written no longer fits, which takes more than one burst.
    mute.stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut sent = 0;
    for n in 0..8_000 {
        let line = format!("{{\"type\":\"nope\",\"n\":{n}}}\n");
        if mute.send_bytes(line.as_bytes()).is_err() {
            break;
        }
        sent += 1;
    }
    mute.stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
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
