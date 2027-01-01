//! What programs have in hand when the server stops, and when it is killed.

use std::thread::JoinHandle;

use phux_core::SessionKey;
use phux_core::block::RunState;
use serde_json::{Value, json};

use super::{announce, block_id, declaration, list_done, named};
use crate::client::Client;
use crate::door::Door;
use crate::life::{session, state};
use crate::server::Server;

/// A program with one block, whose runs end with that. It says that a run
/// ended if it `obeys`, and gives what it heard before the server was gone.
fn program(server: &Server, name: &str, ends_with: &str, obeys: bool) -> JoinHandle<Vec<Value>> {
    let mut declaration = declaration(name);
    declaration["flavors"][0]["facts"]["ends_with"] = json!(ends_with);
    let mut door = Door::open(&server.socket());
    let register = json!({"type": "creator_register", "declaration": declaration});
    door.send_line(&register.to_string());
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "one", name, "work"));
    let block = block_id(&door.until_type("block_announced"));
    door.send_line(&list_done(&ready));
    std::thread::spawn(move || {
        let mut heard = Vec::new();
        while let Ok(line) = door.read_line() {
            let said: Value = serde_json::from_slice(&line).unwrap();
            if obeys && said["type"] == "block_stop" {
                assert_eq!(said["block"], block.as_str());
                let ended = json!({
                    "type": "block_ended", "block": said["block"], "run": said["run"],
                    "generation": said["generation"], "outcome": {"exited": {"code": 0}},
                });
                door.send_line(&ended.to_string());
            }
            heard.push(said);
        }
        heard
    })
}

fn is_told_to_stop(program: JoinHandle<Vec<Value>>) -> bool {
    let heard = program.join().unwrap();
    heard.iter().any(|said| said["type"] == "block_stop")
}

/// Whether one that is by the name of its program ended.
fn has_ended(server: &Server, work: SessionKey, name: &str) -> bool {
    let mut client = Client::new(&server.socket());
    client.watch(work);
    client.until(name, |client| named(client, name).is_some());
    let block = named(&client, name).unwrap().key;
    state(&client, block) == Some(RunState::Ended)
}

#[test]
fn what_a_program_has_in_hand_ends_with_a_server_that_stops() {
    let mut server = Server::new();
    let work = session(&mut Client::new(&server.socket()), "work");
    let obeys = program(&server, "acme.jobs", "creator", true);
    let deaf = program(&server, "acme.deaf", "creator", false);
    let elsewhere = program(&server, "acme.rooms", "itself", true);
    server.restart();
    assert!(is_told_to_stop(obeys));
    assert!(is_told_to_stop(deaf));
    assert!(!is_told_to_stop(elsewhere));
    assert!(has_ended(&server, work, "acme.jobs"));
    assert!(has_ended(&server, work, "acme.deaf"));
    assert!(!has_ended(&server, work, "acme.rooms"));
}

/// It may be back at once, so nothing has ended yet.
#[test]
fn a_program_keeps_what_it_has_when_the_server_is_killed() {
    let mut server = Server::new();
    let work = session(&mut Client::new(&server.socket()), "work");
    let jobs = program(&server, "acme.jobs", "creator", true);
    server.crash();
    assert!(!is_told_to_stop(jobs));
    assert!(!has_ended(&server, work, "acme.jobs"));
}
