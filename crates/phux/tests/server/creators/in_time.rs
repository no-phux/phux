//! A question that is asked for so long only. Whoever asked it may be gone.

use phux_core::block::BlockKey;
use phux_protocol::v2::client::AskAnswer;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::{self as wire, Open, Private, Reply, Verdict};
use serde_json::{Value, json};

use super::{announce, block_id, list_done, named, register};
use crate::cli::phux;
use crate::asks::now_ms;
use crate::client::{Client, same};
use crate::door::Door;
use crate::life::session;
use crate::looks::fresh;
use crate::server::Server;

fn now_ms() -> u64 {
    let since = std::time::UNIX_EPOCH.elapsed().unwrap();
    since.as_millis().try_into().unwrap()
}

/// The program with its room, at the door once more if it has a proof.
fn at_the_door(server: &Server, proof: Option<&str>) -> (Door, Value, Value) {
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", proof));
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "r-81", "Release plan", "work"));
    let announced = door.until_type("block_announced");
    door.send_line(&list_done(&ready));
    let answer = &announced["answer"]["ok"];
    let run = [
        &answer["new"]["run"],
        &answer["known"]["run"],
        &answer["run"],
    ];
    let run = run.into_iter().find(|run| run.is_u64()).expect("a run");
    let about = json!({
        "block": block_id(&announced), "run": run, "generation": ready["generation"],
    });
    (door, ready, about)
}

fn asks(door: &mut Door, about: &Value, id: &str, until: Option<u64>) {
    let mut line = about.clone();
    line["type"] = json!("block_ask");
    line["id"] = json!(id);
    line["revision"] = json!(1);
    line["title"] = json!("Ship it?");
    line["form"] = json!("confirm");
    line["answerable"] = json!(true);
    line["until"] = json!(until);
    door.send_line(&line.to_string());
}

/// The names of what the room asks, as this client knows it.
fn open(client: &Client, block: BlockKey) -> Vec<String> {
    let live = client.mirror.view().and_then(|view| view.live_of(block));
    let asks = live.map_or(&[][..], |live| &live.asks);
    asks.iter().map(|ask| ask.id.clone()).collect()
}

fn says_yes(client: &mut Client, block: BlockKey) -> Verdict {
    let host = same(&client.host);
    let said = client.ask(|request_id| {
        let answer = AskAnswer {
            request_id,
            caller: None,
            block: wire::BlockRef {
                host,
                block: same(&block),
            },
            ask: same(&"ship"),
            revision: 1,
            operation: same(&fresh()),
            reply: Box::new(Private(Open::Known(Reply::Confirm(true)))),
            asked_by: None,
        };
        answer.into()
    });
    match said {
        Ok(ToClient::Answered(answered)) => answered.verdict,
        other => panic!("that is no answer: {other:?}"),
    }
}

fn is_refused_as_settled(door: &mut Door) {
    let refused = door.until_type("refused");
    let why = refused["why"].as_str().unwrap_or("");
    assert!(why.contains("after it was settled"), "{refused}");
}

#[test]
fn a_question_goes_with_its_time_for_everybody_and_a_yes_after_it_is_late() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let mut other = Client::new(&server.socket());
    other.watch(work);
    let (mut door, _ready, about) = at_the_door(&server, None);
    client.until("the room", |client| named(client, "Release plan").is_some());
    let block = named(&client, "Release plan").unwrap().key;
    let until = now_ms() + 1_000;
    asks(&mut door, &about, "ship", Some(until));
    asks(&mut door, &about, "stays", None);
    for client in [&mut client, &mut other] {
        client.until("both", |client| open(client, block) == ["ship", "stays"]);
        client.until("one left", |client| open(client, block) == ["stays"]);
        assert!(now_ms() >= until, "too soon");
    }
    assert_eq!(says_yes(&mut client, block), Verdict::TooLate);
    asks(&mut door, &about, "ship", Some(until + 60_000));
    is_refused_as_settled(&mut door);
    assert_eq!(open(&client, block), ["stays"]);
}

/// The program asks again after it, as it does not know that the time is over.
#[test]
fn a_question_whose_time_passes_during_an_upgrade_goes_too() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let (mut door, ready, about) = at_the_door(&server, None);
    client.until("the room", |client| named(client, "Release plan").is_some());
    let block = named(&client, "Release plan").unwrap().key;
    let until = now_ms() + 1_000;
    asks(&mut door, &about, "ship", Some(until));
    client.until("the question", |client| open(client, block) == ["ship"]);
    phux(&server, &["upgrade", "--json"]).ok();
    drop(door);
    while now_ms() <= until {
        phux(&server, &["ls", "--json"]).ok();
    }

    let (mut door, _ready, about) = at_the_door(&server, ready["proof"].as_str());
    let mut client = Client::new(&server.socket());
    client.watch(work);
    asks(&mut door, &about, "ship", Some(until));
    asks(&mut door, &about, "stays", None);
    client.until("one left", |client| open(client, block) == ["stays"]);
    assert_eq!(says_yes(&mut client, block), Verdict::TooLate);
    asks(&mut door, &about, "ship", Some(until + 60_000));
    is_refused_as_settled(&mut door);
}
