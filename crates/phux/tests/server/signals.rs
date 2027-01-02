//! Signals for the program of a terminal, and how a method may be used.

use std::time::Duration;

use phux_client_core::blocks::{Holder, OpenTab, Request};
use phux_core::OperationId;
use phux_core::block::{BlockKey, OnEnd, Outcome, RunState};
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::Hold;
use phux_protocol::v2::server::{Failed, Failure, ToClient};
use phux_protocol::v2::terminal::{END, FROZEN, SENT, SIGNAL, Signal};

use crate::cli::phux;
use crate::client::{Client, rand_bytes};
use crate::life::{command, made, session, state};
use crate::server::{Server, until};

/// A program that runs until it is ended, whose block stays then, and a view of
/// it.
fn runs(client: &mut Client, script: &str) -> (BlockKey, StreamId) {
    let session = session(client, "work");
    let mut opening = command(&["/bin/sh", "-c", script]);
    opening.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    (block, view)
}

fn fresh() -> OperationId {
    OperationId::from_bytes(rand_bytes())
}

/// Send a signal that arrives.
fn send(client: &mut Client, block: BlockKey, method: &str, signal: Signal, id: OperationId) {
    let sent = client.signal(block, method, signal, id, method == END);
    let ToClient::BlockResult(sent) = sent.unwrap() else {
        panic!("that is no result");
    };
    assert_eq!(sent.result.format.as_str(), SENT);
    assert_eq!(sent.operation.unwrap().as_bytes(), id.as_bytes());
}

fn is_frozen(client: &Client, block: BlockKey) -> bool {
    let live = client.mirror.view().unwrap().live_of(block).unwrap();
    let status = live.status.as_ref();
    status.is_some_and(|status| status.note.as_deref() == Some(FROZEN))
}

/// Everything a view shows once nothing more comes.
fn settled(client: &mut Client, view: StreamId) -> String {
    std::thread::sleep(Duration::from_millis(300));
    client.host_view();
    client.views[&view].text()
}

#[test]
fn a_program_is_frozen_and_goes_on() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let counts = "printf ready; while :; do i=$((i+1)); printf \"$i.\"; sleep 0.02; done";
    let (block, view) = runs(&mut client, counts);
    assert!(!is_frozen(&client, block));
    send(&mut client, block, SIGNAL, Signal::Freeze, fresh());
    client.until("frozen", |client| is_frozen(client, block));
    let had = settled(&mut client, view);
    assert_eq!(settled(&mut client, view), had);
    // Who comes now is told as well.
    let mut late = Client::new(&server.socket());
    late.watch(client.session.unwrap());
    assert!(is_frozen(&late, block));
    send(&mut client, block, SIGNAL, Signal::Resume, fresh());
    client.until("it goes on", |client| {
        !is_frozen(client, block) && client.views[&view].text().len() > had.len()
    });
}

#[test]
fn a_repeated_signal_is_sent_once() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let counts = "trap 'i=$((i+1)); printf \"int$i.\"' INT; printf ready; \
                  while :; do sleep 0.02; done";
    let (block, view) = runs(&mut client, counts);
    let first = fresh();
    send(&mut client, block, SIGNAL, Signal::Interrupt, first);
    client.shows(view, "int1.");
    send(&mut client, block, SIGNAL, Signal::Interrupt, first);
    let shown = settled(&mut client, view);
    assert!(!shown.contains("int2."), "{shown}");
    send(&mut client, block, SIGNAL, Signal::Interrupt, fresh());
    client.shows(view, "int2.");
}

#[track_caller]
fn refused(answer: Result<ToClient, Failed>, reason: &str) {
    let failed = answer.unwrap_err();
    assert_eq!(failed.refusal.unwrap().reason, reason);
    assert_eq!(failed.outcome, Some(Failure::Refused));
}

/// Only the method that is declared to end a program ends one, and only once
/// that is confirmed.
#[test]
fn a_program_is_ended_only_on_purpose() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let (block, _) = runs(&mut client, "printf ready; exec sleep 600");
    let mut ask =
        |method: &str, signal, confirm| client.signal(block, method, signal, fresh(), confirm);
    refused(ask(END, Signal::Kill, false), "not_confirmed");
    refused(ask(SIGNAL, Signal::Kill, true), "refused");
    refused(ask(END, Signal::Freeze, true), "refused");
    refused(ask("no-such", Signal::Kill, true), "not_found");
    assert_eq!(state(&client, block), Some(RunState::Running));
    send(&mut client, block, END, Signal::Kill, fresh());
    client.until("killed", |client| {
        let view = client.mirror.view().unwrap();
        let run = view.block(block).and_then(|block| block.run.as_ref());
        let outcome = run.and_then(|run| run.outcome.as_ref()?.known());
        outcome == Some(&Outcome::Signaled { signal: 9 })
    });
}

/// It can do what it does before it ends, as one that is not frozen can.
#[test]
fn a_frozen_program_is_told_that_it_is_closed() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let script = "trap 'printf bye; exit 3' HUP; printf ready; while :; do sleep 0.02; done";
    let (block, view) = runs(&mut client, script);
    send(&mut client, block, SIGNAL, Signal::Freeze, fresh());
    client.until("frozen", |client| is_frozen(client, block));
    let run = client
        .mirror
        .view()
        .unwrap()
        .block(block)
        .unwrap()
        .run
        .as_ref();
    let run = run.unwrap().id;
    client.done(&Request::stop(block, run, false));
    client.shows(view, "bye");
}

/// What it has to save is saved, as when a terminal is closed.
#[test]
fn a_program_is_told_that_the_command_line_closes_it() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let saved = server.home.path().join("saved");
    let script = format!(
        "trap 'echo yes > {}; exit' HUP; printf ready; while :; do sleep 0.02; done",
        saved.display()
    );
    let (block, _) = runs(&mut client, &script);
    let at = client.mirror.view().unwrap().block(block).unwrap().alias;
    let closed = phux(&server, &["kill", "--yes", &format!("@{}", at.0)]);
    assert_eq!(closed.code, Some(0), "{closed:?}");
    until("what it has is saved", || saved.exists().then_some(()));
}

/// Who froze it may be gone for good. It stays as it was left, the row says
/// so, and anyone else can let it go on.
#[test]
fn a_program_stays_frozen_when_its_holder_leaves() {
    let server = Server::new();
    let mut other = Client::new(&server.socket());
    let counts = "printf ready; while :; do i=$((i+1)); printf \"$i.\"; sleep 0.02; done";
    let (block, view) = runs(&mut other, counts);
    let mut holder = Client::new(&server.socket());
    holder.watch(other.session.unwrap());
    let is_held = |client: &Client| {
        let live = client.mirror.view().unwrap().live_of(block).unwrap();
        live.typed_by(Some(client.id)) != Holder::Nobody
    };
    holder.lease(block, Hold::Take, None).unwrap();
    send(&mut holder, block, SIGNAL, Signal::Freeze, fresh());
    other.until("held and frozen", |other| {
        is_held(other) && is_frozen(other, block)
    });
    drop(holder);
    other.until("free", |other| !is_held(other));
    let had = settled(&mut other, view);
    assert_eq!(settled(&mut other, view), had);
    assert!(is_frozen(&other, block));
    send(&mut other, block, SIGNAL, Signal::Resume, fresh());
    other.until("it goes on", |other| {
        !is_frozen(other, block) && other.views[&view].text().len() > had.len()
    });
}
