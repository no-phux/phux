//! A program that comes back, and what the clients are told of its block.

use phux_core::block::{BlockKey, RunState};
use serde_json::{Value, json};

use super::{Door, announce, block_id, declaration, list_done, named, register};
use crate::client::Client;
use crate::life::session;
use crate::page::{look, pixels};
use crate::server::Server;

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

/// A client would else look at it at once, be refused, and not hear when to
/// look again.
#[test]
fn a_server_that_starts_says_that_no_program_is_back_yet() {
    let mut server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    let announced = door.until_type("block_announced");
    door.send_line(&list_done(&ready));
    let key = block_id(&announced).parse().unwrap();
    client.until("the room", |client| is_down(client, key) == Some(false));
    drop(door);

    server.restart();
    let mut client = Client::new(&server.socket());
    client.watch(work);
    client.until("no program yet", |client| {
        is_down(client, key) == Some(true)
    });
    let mut back = Door::open(&server.socket());
    back.send_line(&register("acme.rooms", ready["proof"].as_str()));
    let again = back.until_type("creator_ready");
    back.send_line(&announce(&again, "r-81", "Release plan", "work"));
    back.until_type("block_announced");
    back.send_line(&list_done(&again));
    client.until("the room again", |client| {
        is_down(client, key) == Some(false)
    });
}
