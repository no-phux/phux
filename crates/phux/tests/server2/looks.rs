//! A client that only looks: whatever it sends, it changes nothing.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{BlockKey, CloseTarget};
use phux_core::{OperationId, Revision, SessionKey, SessionLifetime};
use phux_protocol::v2::client::{
    AskAnswer, BlockCall, DetachClients, FromClient, Hold, Seen, SendInput,
};
use phux_protocol::v2::host::{JSON, RELOAD};
use phux_protocol::v2::server::Failed;
use phux_protocol::v2::terminal::{END, SIGNAL, Signal, TYPED};
use phux_protocol::v2::{self as wire, Open, Private};
use phux_protocol::wire::frame::ErrorCode;

use crate::client::{Client, rand_bytes, same};
use crate::life::{command, made, session, sh};
use crate::server::Server;

pub fn fresh() -> OperationId {
    OperationId::from_bytes(rand_bytes())
}

pub fn not_allowed<T: std::fmt::Debug>(what: &str, answer: Result<T, Failed>) {
    let no = answer.expect_err(what);
    assert_eq!(no.code, ErrorCode::PermissionDenied, "{what}: {no:?}");
}

/// The first answer that is proposed.
fn answer(block: wire::BlockRef, request_id: u32) -> FromClient {
    let yes = wire::Reply::Choice {
        chosen: ["0".to_owned()].into(),
        custom: None,
    };
    let answer = AskAnswer {
        request_id,
        caller: None,
        block,
        ask: "1".parse().unwrap(),
        revision: 1,
        operation: same(&fresh()),
        reply: Box::new(Private(Open::Known(yes))),
        asked_by: None,
    };
    answer.into()
}

fn seen(request_id: u32) -> FromClient {
    let looked = Box::new(wire::Looked { blocks: Vec::new() });
    let seen = Seen {
        request_id,
        caller: None,
        looked,
        asked_by: None,
    };
    seen.into()
}

fn sent(block: wire::BlockRef, request_id: u32) -> FromClient {
    let sent = SendInput {
        request_id,
        caller: None,
        operation: same(&fresh()),
        block,
        act: wire::Act::Program,
        input: wire::Opaque::new(TYPED, &b"typed"[..]),
        quiet_ms: None,
        for_reader: None,
        run: None,
        asked_by: None,
    };
    sent.into()
}

pub fn dismissed(request_id: u32) -> FromClient {
    let others = DetachClients {
        request_id,
        caller: None,
        session: None,
        asked_by: None,
    };
    others.into()
}

fn reloaded(request_id: u32) -> FromClient {
    let reload = BlockCall {
        request_id,
        caller: None,
        to: Box::new(wire::Target::Host),
        method: RELOAD.to_owned(),
        args: wire::Opaque::new(JSON, "{}"),
        operation: same(&fresh()),
        confirm: None,
        within_ms: None,
        asked_by: None,
    };
    reload.into()
}

fn ensure(name: &str) -> Request {
    let attrs = same(&serde_json::json!({}));
    Request::ensure_session(name.to_owned(), SessionLifetime::Persistent, attrs, &[])
}

/// One for each right that a change of records takes.
fn changes(session: SessionKey, block: BlockKey) -> [(&'static str, Request); 5] {
    let shell = OpenTab::of(sh());
    [
        ("a tab", Request::open_tab(session, None, &shell)),
        ("a session", ensure("new")),
        ("a close", Request::close(CloseTarget::Block(block), 0)),
        ("a name", Request::rename_block(block, Some("mine".into()))),
        ("a run", Request::run_again(block, Revision::FIRST, None)),
    ]
}

#[test]
fn who_only_looks_changes_nothing() {
    let server = Server::new();
    let mut owner = Client::new(&server.socket());
    let session = session(&mut owner, "work");
    let script = r"stty -echo; printf '\033]2;phux-ask[q]:Go on?s=yes|no\007'; exec cat";
    let program = command(&["/bin/sh", "-c", script]);
    let block = made(&owner.done(&Request::open_tab(session, None, &OpenTab::of(program))));
    let view = owner.open_view(block, Some((80, 24)));

    let mut looker = Client::that_looks(&server.socket());
    // It finds a session that is there by its name, as every client does.
    let found = looker.done(&ensure("work")).session.unwrap();
    assert_eq!(same::<SessionKey>(&found), session);
    looker.watch(session);
    looker.until("the question", |looker| {
        let live = looker.mirror.view().and_then(|view| view.live_of(block));
        live.is_some_and(|live| !live.asks.is_empty())
    });
    let sees = looker.open_view(block, Some((20, 5)));
    looker.type_in(sees, "typed");
    looker.until("a refusal", |looker| !looker.refused.is_empty());

    let at = wire::BlockRef {
        host: same(&looker.host),
        block: same(&block),
    };
    let answered = looker.ask(|request| answer(at, request));
    not_allowed("an answer", answered);
    let interrupts = looker.signal(block, SIGNAL, Signal::Interrupt, fresh(), false);
    not_allowed("a signal", interrupts);
    let kills = looker.signal(block, END, Signal::Kill, fresh(), true);
    not_allowed("an end", kills);
    not_allowed("the keyboard", looker.lease(block, Hold::Take, None));
    not_allowed("a size", looker.claim(block, Hold::Pin));
    not_allowed("a look", looker.ask(seen));
    not_allowed("input", looker.ask(|request| sent(at, request)));
    not_allowed("the others' leave", looker.ask(dismissed));
    not_allowed("other plugins", looker.ask(reloaded));
    for (what, change) in changes(session, block) {
        not_allowed(what, looker.apply(fresh(), &change));
    }

    // The program heard nothing of all that.
    owner.type_in(view, "mine\n");
    owner.shows(view, "mine");
    let screen = &owner.views[&view];
    assert!(!screen.text().contains("typed"), "{}", screen.text());
    let size = screen.size.as_ref().unwrap();
    assert_eq!((size.width, size.height), (80, 24));
    let sessions = owner.host_view().sessions;
    assert!(sessions.iter().all(|line| line.session.name != "new"));
}
