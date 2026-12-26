//! What Git says of the folder a terminal is in, and files beside it; folders
//! of the host; and what runs in a terminal.

use std::process::Command;

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::OperationId;
use phux_core::block::{BlockKey, OnEnd, RunState};
use phux_protocol::checkout::CheckoutAnswer;
use phux_protocol::v2::client::{AskAnswer, BlockRead};
use phux_protocol::v2::server::{Failed, ToClient};
use phux_protocol::v2::terminal::{
    CHECKOUT, COMMAND_JSON, CREATOR, FILE, GET_FILE, LIST_DIRECTORY, REPLY,
};
use phux_protocol::v2::{self as wire, Open, Private};
use phux_protocol::wire::frame::{ErrorCode, FrameKind, TYPE_DIRECTORY_LISTING};
use serde_json::json;

use crate::client::{Client, rand_bytes, same};
use crate::life::{command, made, session};
use crate::server::Server;

fn read(
    client: &mut Client,
    block: BlockKey,
    method: &str,
    args: &serde_json::Value,
) -> Result<wire::Opaque, Failed> {
    let at = wire::BlockRef {
        host: wire::HostKey::from_bytes(*client.host.as_bytes()),
        block: same(&block),
    };
    read_of(client, wire::Target::Block(at), method, args)
}

fn read_of(
    client: &mut Client,
    to: wire::Target,
    method: &str,
    args: &serde_json::Value,
) -> Result<wire::Opaque, Failed> {
    let ask = |request_id| {
        let ask = BlockRead {
            request_id,
            caller: None,
            to: Box::new(to),
            method: method.to_owned(),
            args: wire::Opaque::new(COMMAND_JSON, args.to_string()),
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
fn a_terminal_tells_of_its_checkout_and_of_files() {
    let server = Server::new();
    let work = server.home.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let git = Command::new("git").arg("init").current_dir(&work).output();
    assert!(git.unwrap().status.success());
    let file = work.join("new.txt");
    std::fs::write(&file, "hello\n").unwrap();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let script = format!("cd '{}'; printf ready; exec cat", work.display());
    let shell = command(&["/bin/sh", "-c", &script]);
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(shell))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");

    let status = read(&mut client, block, CHECKOUT, &json!({"op": "status"})).unwrap();
    let status: CheckoutAnswer = serde_json::from_slice(&status.bytes).unwrap();
    let CheckoutAnswer::Status(status) = status else {
        panic!("{status:?}");
    };
    let paths: Vec<_> = status.entries.iter().map(|entry| &*entry.path).collect();
    assert_eq!(paths, ["new.txt"]);

    let part = json!({"path": file, "offset": 2, "max_bytes": 3});
    let part = read(&mut client, block, GET_FILE, &part).unwrap();
    assert_eq!(part.format.as_str(), FILE);
    // The size of all of it, a counted piece, and no digest before the end.
    assert_eq!(&part.bytes[..], b"\0\0\0\0\0\0\0\x06\0\0\0\x03llo\0");

    // A read changes nothing, and what it does not know is said so.
    let stage = json!({"op": "stage", "paths": ["new.txt"]});
    let refused = read(&mut client, block, CHECKOUT, &stage).unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidCommand);
    let index = work.join(".git/index");
    assert!(!index.exists(), "it was staged all the same");
    let unknown = read(&mut client, block, "NEWER", &json!({})).unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    let nobody = BlockKey::from_bytes([9; 16]);
    let hidden = read(&mut client, nobody, CHECKOUT, &json!({"op": "status"}));
    assert_eq!(hidden.unwrap_err().code, ErrorCode::NotFound);
}

#[test]
fn folders_of_the_host_are_listed() {
    let server = Server::new();
    let work = server.home.path().join("work");
    std::fs::create_dir_all(work.join("inner")).unwrap();
    let mut client = Client::new(&server.socket());
    let creator = wire::Target::Creator(CREATOR.parse().unwrap());
    let ask = json!({"path": work});
    let listed = read_of(&mut client, creator, LIST_DIRECTORY, &ask).unwrap();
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
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let program = command(&["/bin/sh", "-c", "printf ready; sleep 1000 & wait"]);
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(program))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    client.until("what runs", |client| {
        let occupant = client.occupants.get(&block);
        occupant.is_some_and(|occupant| occupant.foreground == "sh")
    });
}

/// A question in the title, as agents ask it, answered from elsewhere.
#[test]
fn the_answer_to_a_question_is_typed_for_the_program() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    client.watch(session);
    let script = r"printf '\033]2;phux-ask[q]:Go on?s=yes|no\007'; read a; printf 'got %s' $a; cat";
    let program = command(&["/bin/sh", "-c", script]);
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
