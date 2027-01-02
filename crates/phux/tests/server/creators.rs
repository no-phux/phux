//! A program of its own, on the real socket.

use std::time::Instant;

use phux_core::block::{Block, BlockKey, RunState};
use serde_json::{Value, json};

use crate::cli::phux;
use crate::client::Client;
use crate::door::Door;
use crate::life::session;
use crate::page::{look, pixels};
use crate::server::{SOON, Server};

mod flood;
mod in_time;
mod leaves;
mod lines;
mod mistakes;
mod reads;
mod ties;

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

pub fn announce(ready: &Value, external: &str, name: &str, session: &str) -> String {
    json!({
        "type": "block_announce",
        "generation": ready["generation"],
        "announce": {
            "external": external, "flavor": "room", "name": name, "session": session,
        },
    })
    .to_string()
}

pub fn list_done(ready: &Value) -> String {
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

pub fn block_id(announced: &Value) -> String {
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
    let room = named(&client, "Release plan").unwrap();
    let (key, at) = (room.key, format!("@{}", room.alias.0));
    assert_eq!(key.to_string(), id);
    let capabilities = phux(&server, &["--capabilities", "--json"]).json();
    let kinds = &capabilities["kinds"];
    assert_eq!(kinds["server_answered"], true);
    let creators = kinds["creators"].as_array().unwrap();
    let only = |name: &str| {
        let mut matching = creators.iter().filter(|one| one["name"] == name);
        let first = matching.next().unwrap();
        assert!(matching.next().is_none(), "duplicate {name}");
        first
    };
    let rooms = only("acme.rooms");
    assert_eq!(rooms["built_in"], false);
    assert_eq!(rooms["flavors"][0]["name"], "room");
    assert_eq!(only("phux.terminal")["built_in"], true);
    let ran = phux(&server, &["run", &at, "ls"]).err;
    assert!(
        ran.contains(&format!("{at} has no screen of text")),
        "{ran}"
    );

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

/// Its record still says that it runs, which nobody can tell now.
#[test]
fn a_block_whose_program_is_away_says_so_until_it_is_back() {
    let mut server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    door.until_type("block_announced");
    door.send_line(&list_done(&ready));
    client.until("the room", |client| is_away(client) == Some(false));

    drop(door);
    client.until("nobody there", |client| is_away(client) == Some(true));
    server.restart();
    let mut client = Client::new(&server.socket());
    client.watch(work);
    client.until("still nobody", |client| is_away(client) == Some(true));

    let mut back = Door::open(&server.socket());
    back.send_line(&register("acme.rooms", ready["proof"].as_str()));
    let ready = back.until_type("creator_ready");
    back.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    back.until_type("block_announced");
    back.send_line(&list_done(&ready));
    client.until("it is back", |client| is_away(client) == Some(false));
}

fn is_away(client: &Client) -> Option<bool> {
    let key = named(client, "Release plan")?.key;
    Some(client.mirror.view()?.live_of(key)?.down.is_some())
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
