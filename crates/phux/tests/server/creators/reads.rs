//! What a person read is what their yes starts, whatever happens in between.

use std::error::Error;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::thread::JoinHandle;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use phux_client_core::blocks::{OpenTab, Opening, Request};
use phux_core::block::{BlockKey, FlavorRef, OnEnd, Opaque, RunState};
use phux_core::{OperationId, SessionKey};
use serde_json::{Value, json};

use super::{declaration, list_done};
use crate::cli::phux;
use crate::client::{Client, rand_bytes};
use crate::door::Door;
use crate::goes_on::review;
use crate::life::{made, session, state};
use crate::server::Server;

type Tested = Result<(), Box<dyn Error>>;

const FORMAT: &str = "acme.none/1";

/// It says something else each time it is asked what it would run, and all that
/// it starts ends at once.
struct Runner {
    stream: UnixStream,
    proof: String,
    started: JoinHandle<Vec<String>>,
}

impl Runner {
    fn new(server: &Server, name: &'static str, proof: Option<&str>) -> Self {
        let mut declaration = declaration("acme.runs");
        let flavor = &mut declaration["flavors"][0];
        flavor["opens"] = json!(true);
        flavor["open_need"] = json!({ "verbs": ["create"] });
        flavor["facts"]["can_run_again"] = json!(true);
        let mut register = json!({ "type": "creator_register", "declaration": declaration });
        if let Some(proof) = proof {
            register["proof"] = json!(proof);
        }
        let mut door = Door::open(&server.socket());
        door.send_line(&register.to_string());
        let ready = door.until_type("creator_ready");
        door.send_line(&list_done(&ready));
        Self {
            stream: door.stream.try_clone().unwrap(),
            proof: ready["proof"].as_str().unwrap().to_owned(),
            started: std::thread::spawn(move || runs(door, name)),
        }
    }

    /// What it started until now. Then it is gone.
    fn leaves(self) -> Vec<String> {
        drop(self.stream.shutdown(Shutdown::Both));
        self.started.join().unwrap()
    }
}

fn runs(mut door: Door, name: &str) -> Vec<String> {
    let (mut started, mut asked) = (Vec::new(), 0);
    while let Ok(line) = door.read_line() {
        let said: Value = serde_json::from_slice(&line).unwrap();
        if said["type"] == "review_start" {
            asked += 1;
            let words = format!("{name} {asked}");
            let ok = json!({
                "options": { "format": FORMAT, "bytes": STANDARD.encode(&words) },
                "summary": { "argv": [words] }, "needs_owner": true,
            });
            let answer = json!({ "type": "start_review", "request": said["request"], "answer": { "ok": ok } });
            door.send_line(&answer.to_string());
        } else if said["type"] == "block_start" {
            let start = &said["start"];
            let options = STANDARD.decode(start["options"]["bytes"].as_str().unwrap());
            started.push(String::from_utf8(options.unwrap()).unwrap());
            let mut line = json!({
                "type": "block_started", "block": start["block"]["block"],
                "run": start["run"], "generation": said["generation"],
            });
            door.send_line(&line.to_string());
            line["type"] = json!("block_ended");
            line["outcome"] = json!({ "exited": { "code": 0 } });
            door.send_line(&line.to_string());
        }
    }
    started
}

/// A block that ran "first" and ended.
fn ended(client: &mut Client) -> Result<(SessionKey, BlockKey), Box<dyn Error>> {
    let work = session(client, "work");
    let flavor = FlavorRef {
        creator: "acme.runs".parse()?,
        flavor: "room".parse()?,
        from: None,
        base: None,
    };
    let mut opening = Opening::new(
        flavor,
        Opaque {
            format: FORMAT.into(),
            bytes: b"first".to_vec().into(),
        },
    );
    opening.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(work, None, &OpenTab::of(opening))));
    client.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    Ok((work, block))
}

/// Says yes to what has this digest. Why not, if it does not run.
fn yes(client: &mut Client, block: BlockKey, digest: [u8; 32]) -> Result<Option<String>, String> {
    let row = client.mirror.view().and_then(|view| view.block(block));
    let seen = row.ok_or("no block")?.revision;
    let yes = Request::run_reviewed(block, seen, digest);
    let id = OperationId::from_bytes(rand_bytes());
    if let Err(no) = client.apply(id, &yes) {
        let why = no.refusal.as_ref().map(|no| no.reason.clone());
        return Ok(Some(why.ok_or_else(|| format!("{no:?}"))?));
    }
    client.until("it ran again", |client| {
        let row = client.mirror.view().and_then(|view| view.block(block));
        let has_changed = row.is_some_and(|row| row.revision > seen);
        has_changed && state(client, block) == Some(RunState::Ended)
    });
    Ok(None)
}

#[test]
fn a_yes_starts_what_was_read_though_its_program_says_something_else_now() -> Tested {
    let server = Server::new();
    let runner = Runner::new(&server, "one", None);
    let mut client = Client::new(&server.socket());
    let (_, block) = ended(&mut client)?;
    let old = review(&mut client, block)?;
    let new = review(&mut client, block)?;
    assert_eq!((&*old.argv[0], &*new.argv[0]), ("one 1", "one 2"));
    // Somebody read it again since, and that counts.
    let no = yes(&mut client, block, old.options_digest)?;
    assert_eq!(no.as_deref(), Some("not_reviewed"));
    assert_eq!(yes(&mut client, block, new.options_digest)?, None);
    // It ran since, so that is not good for another time.
    let no = yes(&mut client, block, new.options_digest)?;
    assert_eq!(no.as_deref(), Some("not_reviewed"));
    assert_eq!(runner.leaves(), ["first", "one 2"]);
    Ok(())
}

#[test]
fn a_yes_starts_what_was_read_though_its_program_is_another_one_now() -> Tested {
    let server = Server::new();
    let runner = Runner::new(&server, "one", None);
    let mut client = Client::new(&server.socket());
    let (work, block) = ended(&mut client)?;
    let read = review(&mut client, block)?;
    assert_eq!(read.argv, ["one 1"]);
    let proof = runner.proof.clone();
    assert_eq!(runner.leaves(), ["first"]);
    let runner = Runner::new(&server, "two", Some(&proof));
    // Another one is there as soon as the server heard all that it has.
    let mut client = Client::new(&server.socket());
    client.watch(work);
    assert_eq!(yes(&mut client, block, read.options_digest)?, None);
    assert_eq!(runner.leaves(), ["one 1"]);
    Ok(())
}

/// The next server was not there when it was read. It starts nothing until it
/// is read again.
#[test]
fn a_yes_to_what_was_read_before_an_upgrade_starts_nothing() -> Tested {
    let server = Server::new();
    let runner = Runner::new(&server, "one", None);
    let mut client = Client::new(&server.socket());
    let (work, block) = ended(&mut client)?;
    let read = review(&mut client, block)?;
    phux(&server, &["upgrade", "--json"]).ok();
    let proof = runner.proof.clone();
    assert_eq!(runner.leaves(), ["first"]);
    let runner = Runner::new(&server, "two", Some(&proof));
    let mut client = Client::new(&server.socket());
    client.watch(work);
    let no = yes(&mut client, block, read.options_digest)?;
    assert_eq!(no.as_deref(), Some("not_reviewed"));
    let read = review(&mut client, block)?;
    assert_eq!(read.argv, ["two 1"]);
    assert_eq!(yes(&mut client, block, read.options_digest)?, None);
    assert_eq!(runner.leaves(), ["two 1"]);
    Ok(())
}
