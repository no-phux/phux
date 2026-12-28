//! What Git says of a folder, files and folders of the host; and what runs in
//! a terminal.

use std::process::Command;

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::OperationId;
use phux_core::block::{OnEnd, RunState};
use phux_protocol::checkout::CheckoutAnswer;
use phux_protocol::search::{SearchHit, SearchPage, SearchSkip, SearchSkipReason};
use phux_protocol::v2::client::{AskAnswer, BlockRead};
use phux_protocol::v2::host::{
    AGENTS, AWAKE, CHECKOUT, FILE, FOLDER, JSON, KEEP_AWAKE, PIECE, PUT, REPLY, SEARCH,
};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::v2::{self as wire, Open, Private};
use phux_protocol::wire::frame::{ErrorCode, FrameKind, TYPE_DIRECTORY_LISTING};
use serde_json::json;

use crate::asks::Here;
use crate::cli::{claude, phux};
use crate::client::{Client, rand_bytes, same};
use crate::life::{command, made, session};
use crate::server::{Server, until};

pub fn read(
    client: &mut Client,
    method: &str,
    args: &serde_json::Value,
) -> Result<wire::Opaque, Failed> {
    let ask = |request_id| {
        let ask = BlockRead {
            request_id,
            caller: None,
            to: Box::new(wire::Target::Host),
            method: method.to_owned(),
            args: wire::Opaque::new(JSON, args.to_string()),
            asked_by: None,
        };
        ask.into()
    };
    match client.ask(ask)? {
        ToClient::BlockResult(answer) => Ok(answer.result),
        other => panic!("that is no answer: {other:?}"),
    }
}

#[test]
fn the_host_tells_of_a_checkout_and_of_files() {
    let server = Server::new();
    let work = server.home.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let git = Command::new("git").arg("init").current_dir(&work).output();
    assert!(git.unwrap().status.success());
    let file = work.join("new.txt");
    std::fs::write(&file, "hello\n").unwrap();
    let mut client = Client::new(&server.socket());
    let ask = |folder: &str, request| json!({"folder": folder, "request": request});
    let folder = work.to_str().unwrap();

    let status = ask(folder, json!({"op": "status"}));
    let status = read(&mut client, CHECKOUT, &status).unwrap();
    let status: CheckoutAnswer = serde_json::from_slice(&status.bytes).unwrap();
    let CheckoutAnswer::Status(status) = status else {
        panic!("{status:?}");
    };
    let paths: Vec<_> = status.entries.iter().map(|entry| &*entry.path).collect();
    assert_eq!(paths, ["new.txt"]);

    let part = json!({"path": file, "offset": 2, "max_bytes": 3});
    let part = read(&mut client, FILE, &part).unwrap();
    assert_eq!(part.format.as_str(), PIECE);
    // The size of all of it, a counted piece, and no digest before the end.
    assert_eq!(&part.bytes[..], b"\0\0\0\0\0\0\0\x06\0\0\0\x03llo\0");

    // A read changes nothing, and what it does not know is said so.
    let stage = ask(folder, json!({"op": "stage", "paths": ["new.txt"]}));
    let refused = read(&mut client, CHECKOUT, &stage).unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidCommand);
    let index = work.join(".git/index");
    assert!(!index.exists(), "it was staged all the same");
    let unknown = read(&mut client, "host.newer", &json!({})).unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    let relative = ask("work", json!({"op": "status"}));
    let relative = read(&mut client, CHECKOUT, &relative).unwrap_err();
    assert_eq!(relative.code, ErrorCode::InvalidCommand);

    // It waits until the folder is not as it was seen.
    let wait = |seen: &str| ask(folder, json!({"op": "wait", "seen": seen}));
    let stamp = |answer: wire::Opaque| match serde_json::from_slice(&answer.bytes).unwrap() {
        CheckoutAnswer::Stamp { stamp } => stamp,
        other => panic!("{other:?}"),
    };
    let seen = stamp(read(&mut client, CHECKOUT, &wait("")).unwrap());
    std::fs::write(work.join("other.txt"), "x").unwrap();
    let now = stamp(read(&mut client, CHECKOUT, &wait(&seen)).unwrap());
    assert_ne!(now, seen);

    // Who only looks sees what is in the blocks, and no more of the machine.
    let mut looker = Client::that_looks(&server.socket());
    let status = ask(folder, json!({"op": "status"}));
    let part = json!({"path": file, "offset": 0, "max_bytes": 3});
    for (method, args) in [
        (CHECKOUT, status),
        (FILE, part),
        (FOLDER, json!({"path": ""})),
        (AGENTS, json!({})),
        (PUT, json!({})),
    ] {
        let no = read(&mut looker, method, &args).unwrap_err();
        assert_eq!(no.code, ErrorCode::PermissionDenied, "{method}");
    }
}

#[test]
fn folders_of_the_host_are_listed() {
    let server = Server::new();
    let work = server.home.path().join("work");
    std::fs::create_dir_all(work.join("inner")).unwrap();
    let mut client = Client::new(&server.socket());
    let ask = json!({"path": work});
    let listed = read(&mut client, FOLDER, &ask).unwrap();
    assert_eq!(listed.format.as_str(), REPLY);
    // It is the 1.x message without the length and the type before it.
    let length = u32::try_from(listed.bytes.len() + 1).unwrap().to_be_bytes();
    let frame = [&length[..], &[TYPE_DIRECTORY_LISTING], &listed.bytes].concat();
    let (message, _) = FrameKind::decode(&frame).unwrap();
    let FrameKind::DirectoryListing { result, .. } = message else {
        panic!("{message:?}");
    };
    let entries = result.unwrap().entries;
    let names: Vec<_> = entries.iter().map(|entry| &*entry.name).collect();
    assert_eq!(names, ["inner"]);
}

/// Closing a pane asks only when that would end a program.
#[test]
fn a_terminal_tells_what_runs_in_it() {
    let server = Server::new();
    // Where the program of this server's terminals starts.
    let mut git = Command::new("git");
    git.args(["init", "-b", "topic"])
        .current_dir(server.home.path());
    assert!(git.output().unwrap().status.success());
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let program = command(&["/bin/sh", "-c", "printf ready; sleep 1000 & wait"]);
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(program))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    client.until("what runs", |client| {
        let occupant = client.occupants.get(&block);
        occupant.is_some_and(|occupant| {
            occupant.foreground == "sh" && occupant.branch.as_deref() == Some("topic")
        })
    });
}

/// A question in the title, as agents ask it, answered from elsewhere.
#[test]
fn the_answer_to_a_question_is_typed_for_the_agent() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let script = r"stty -icanon; printf '\033]2;phux-ask[q]:Go on?s=yes|no\007'; read a; printf 'got %s' $a; cat";
    let program = command(&[&claude(&server), "-c", script]);
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(program))));
    let view = client.open_view(block, Some((80, 24)));
    client.until("the question", |client| {
        let live = client.mirror.view().and_then(|view| view.live_of(block));
        live.is_some_and(|live| !live.asks.is_empty())
    });
    let live = client.mirror.view().and_then(|view| view.live_of(block));
    let ask = live.unwrap().asks[0].clone();
    assert_eq!(ask.title, "Go on");
    let at = wire::BlockRef {
        host: wire::HostKey::from_bytes(*client.host.as_bytes()),
        block: same(&block),
    };
    let (id, revision) = (same(&ask.id), ask.revision);
    let answer = client.ask(|request_id| {
        let chosen = wire::Reply::Choice {
            chosen: ["1".to_owned()].into(),
            custom: None,
        };
        AskAnswer {
            request_id,
            caller: None,
            block: at,
            ask: id,
            revision,
            operation: same(&OperationId::from_bytes(rand_bytes())),
            reply: Box::new(Private(Open::Known(chosen))),
            asked_by: None,
        }
        .into()
    });
    let Ok(ToClient::Answered(answered)) = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(answered.verdict, wire::Verdict::Taken);
    client.shows(view, "got no");
}

/// A program's question does not outlive the program that asked it.
#[test]
fn a_question_ends_with_the_program_that_asked_it() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let script = r"printf '\033]2;phux-ask[q]:Go on?s=yes|no\007'; sleep 0.5";
    let mut opening = command(&["/bin/sh", "-c", script]);
    opening.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    client.until("the question", |client| {
        let live = client.mirror.view().and_then(|view| view.live_of(block));
        live.is_some_and(|live| !live.asks.is_empty())
    });
    client.until("it ended", |client| {
        crate::life::state(client, block) == Some(RunState::Ended)
    });
    let live = client.mirror.view().and_then(|view| view.live_of(block));
    assert!(
        live.is_none_or(|live| live.asks.is_empty()),
        "it still asks: {:?}",
        live.map(|live| &live.asks)
    );
}

/// Every answer to a search, put together.
fn search(client: &mut Client, blocks: &[wire::BlockRef], text: &str) -> SearchPage {
    let mut all = SearchPage::default();
    loop {
        let ask = json!({
            "blocks": blocks, "text": text, "exact": false, "each": 5000, "limit": 200,
            "after": all.next,
        });
        let page = read(client, SEARCH, &ask).unwrap();
        let page: SearchPage = serde_json::from_slice(&page.bytes).unwrap();
        all.hits.extend(page.hits);
        all.skipped.extend(page.skipped);
        all.next = page.next;
        if all.next.is_none() {
            return all;
        }
    }
}

/// Every line once, newest first, for one that only looks too. A block that is
/// not there is not told of, and one of a kind without text is.
#[test]
fn text_is_found_in_all_that_blocks_hold() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let count = "i=0; while [ $i -lt 900 ]; do i=$((i+1)); echo Row $i; done; printf ready; cat";
    let mut program = command(&["/bin/sh", "-c", count]);
    program.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(program))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    let at = |block| wire::BlockRef {
        host: wire::HostKey::from_bytes(*client.host.as_bytes()),
        block,
    };
    let blocks = [at(wire::BlockKey::from_bytes([9; 16])), at(same(&block))];
    let mut looker = Client::that_looks(&server.socket());
    let page = search(&mut looker, &blocks, "row ");
    let found: Vec<_> = page.hits.iter().map(|hit| hit.text.clone()).collect();
    let rows: Vec<_> = (1..=900).rev().map(|row| format!("Row {row}")).collect();
    assert_eq!(found, rows);
    assert_eq!(page.skipped, []);
    let SearchHit { pane, up, .. } = page.hits[0];
    assert_eq!((pane, up), (1, 1));
    // Its program ends, and a person still sees the rows.
    client.type_in(view, "\x04");
    client.until("the end", |client| client.views[&view].end.is_some());
    let page = search(&mut looker, &blocks, "row ");
    let found: Vec<_> = page.hits.iter().map(|hit| hit.text.clone()).collect();
    assert_eq!((found, page.skipped), (rows, Vec::new()));
    let no = read(&mut looker, SEARCH, &json!({"blocks": blocks, "text": ""}));
    assert_eq!(no.unwrap_err().code, ErrorCode::InvalidCommand);

    let (here, mut client) = Here::new();
    let block = wire::BlockRef {
        host: same(&here.host),
        block: same(&here.block),
    };
    let page = search(&mut client, &[block], "hello");
    let why = SearchSkipReason::NoText;
    assert_eq!(page.skipped, [SearchSkip { pane: 0, why }]);
}

/// The whole server is kept awake or not, so whoever only looks may see that and
/// not change it.
#[test]
fn a_client_says_when_the_computer_stays_awake() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let mut looker = Client::that_looks(&server.socket());
    let mut awake = move || -> serde_json::Value {
        let answer = read(&mut looker, AWAKE, &json!({})).unwrap();
        serde_json::from_slice(&answer.bytes).unwrap()
    };
    assert_eq!(awake(), json!(null));
    let keep = |client: &mut Client, mode: &str| {
        let args = wire::Opaque::new(JSON, json!({ "mode": mode }).to_string());
        let operation = OperationId::from_bytes(rand_bytes());
        client.call(wire::Target::Host, KEEP_AWAKE, args, operation, false)
    };
    keep(&mut client, "while-agents-work").unwrap();
    let idle = json!({"state": "idle", "working": 0, "mode": "while-agents-work"});
    until("it is heard", || (awake() == idle).then_some(()));
    let status = phux(&server, &["status", "--json"]).json();
    assert_eq!(status["keep_awake"], idle);
    assert!(keep(&mut client, "sometimes").is_err());
    let mut looker = Client::that_looks(&server.socket());
    let no = keep(&mut looker, "off").unwrap_err();
    assert_eq!(no.code, ErrorCode::PermissionDenied);
    keep(&mut client, "off").unwrap();
    until("it is off", || awake().is_null().then_some(()));
}
