//! Making blocks and sessions.

use phux_client_core::blocks::{NotDone, OpenStack, OpenTab, Opening, Request, Then};
use phux_core::block::{FlavorRef, LayoutNode, Opaque, PlaceAt, Side};
use phux_core::{Attrs, SessionLifetime};
use phux_protocol::wire::frame::{Command, CreatePlacement};

use crate::client::{Client, block};
use crate::server::Server;

fn shell() -> Opening {
    opening("phux.terminal", "shell", "")
}

fn opening(creator: &str, flavor: &str, options: &str) -> Opening {
    let made_by = FlavorRef {
        creator: creator.parse().unwrap(),
        flavor: flavor.parse().unwrap(),
        from: None,
        base: None,
    };
    let options = Opaque {
        format: "v1.launch/1".into(),
        bytes: options.as_bytes().to_vec().into(),
    };
    Opening::new(made_by, options)
}

#[test]
fn a_new_block_is_placed_from_the_start_and_gets_the_keyboard() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let options = r#"{"terminal":{"argv":["top"],"cwd":null,"env":[["A","b"]]}}"#;
    let command = opening("phux.terminal", "command", options);
    let at = PlaceAt::Beside {
        block: block(a),
        side: Side::Right,
        share: None,
    };
    let operation = one.ask(&Request::open(&command, at, None));
    one.own.asked(operation, Then::Focus);
    one.talk(&mut server);
    assert_eq!(one.own.focused(one.view()), Some(block(a)));
    let made = one.outcomes[0].result.clone().unwrap().blocks[0];

    one.sync(&server);
    assert_eq!(one.tabs(), [vec![block(a), made.block]]);
    assert_eq!(one.own.focused(one.view()), Some(made.block));
    let row = one.view().block(made.block).unwrap();
    assert_eq!(row.alias, made.alias);
    assert_eq!(row.run.as_ref().unwrap().id, made.run.unwrap());
    let [
        Command::ResourceCreate {
            launch, placement, ..
        },
    ] = &server.heard[..]
    else {
        panic!("{:?}", server.heard);
    };
    let launch = launch.as_ref().unwrap();
    assert_eq!(launch.command, ["top"]);
    assert_eq!(launch.env, [("A".to_owned(), "b".to_owned())]);
    assert!(matches!(
        placement.as_deref(),
        Some(CreatePlacement::Beside { .. })
    ));
}

#[test]
fn a_place_1x_can_not_make_at_once_takes_a_second_step() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let left = PlaceAt::Beside {
        block: block(a),
        side: Side::Left,
        share: None,
    };
    let operation = one.ask(&Request::open(&shell(), left, None));
    one.own.asked(operation, Then::Focus);
    one.talk(&mut server);
    one.sync(&server);
    let made = one.outcomes[0].result.clone().unwrap().blocks[0].block;
    assert_eq!(one.tabs(), [vec![made, block(a)]]);
    assert_eq!(one.own.focused(one.view()), Some(made));

    let tab = OpenTab {
        name: Some("new".to_owned()),
        locked: true,
        ..OpenTab::of(shell())
    };
    let done = one.does(&mut server, &Request::open_tab(work, Some(0), &tab));
    let tab = one.view().tabs().next().unwrap();
    assert_eq!(done.tabs, [tab.key]);
    assert_eq!((tab.name.as_deref(), tab.locked), (Some("new"), true));

    let tab = OpenTab {
        locked: true,
        ..OpenTab::of(shell())
    };
    let done = one.does(&mut server, &Request::open_tab(work, None, &tab));
    let tab = one.view().tabs().last().unwrap();
    assert_eq!((done.tabs, tab.locked), (vec![tab.key], true));
}

#[test]
fn a_new_block_whose_place_went_meanwhile_gets_its_own_tab() {
    let mut server = Server::new();
    let work = server.session("work");
    let [a, b] = [server.pane(work), server.pane(work)];
    let mut one = Client::new(&server, work, 1);
    server.exits(b, 0);
    let left = PlaceAt::Beside {
        block: block(b),
        side: Side::Left,
        share: None,
    };
    let done = one.does(&mut server, &Request::open(&shell(), left, None));
    assert_eq!(one.tabs(), [vec![block(a)], vec![done.blocks[0].block]]);
}

#[test]
fn a_session_is_made_and_found() {
    let mut server = Server::new();
    let work = server.session("work");
    server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let make = |ensure: bool, name: &str| {
        let (name, attrs) = (name.to_owned(), Attrs::default());
        let tabs = [OpenTab::of(shell())];
        let life = SessionLifetime::Ephemeral;
        if ensure {
            Request::ensure_session(name, life, attrs, &tabs)
        } else {
            Request::create_session(name, life, attrs, &tabs)
        }
    };
    let done = one.does(&mut server, &make(false, "new"));
    let session = done.session.unwrap();
    let host = one.host.view().unwrap();
    let line = host.session(host.host(), session).unwrap();
    assert_eq!((line.session.name.as_str(), line.blocks), ("new", 1));
    assert_eq!(one.refused(&mut server, &make(false, "new")), "name_taken");
    let found = one.does(&mut server, &make(true, "new"));
    assert_eq!(found.session, Some(session));
}

#[test]
fn what_1x_can_not_do_is_refused_before_anything_is_sent() {
    let mut server = Server::new();
    let (work, play) = (server.session("work"), server.session("play"));
    let [a, b] = [server.pane(work), server.pane(play)];
    let mut one = Client::new(&server, work, 1);
    let new_tab = || PlaceAt::NewTab {
        session: work,
        index: None,
        name: None,
    };
    let two = OpenTab {
        name: None,
        locked: false,
        layout: LayoutNode::Leaf(OpenStack {
            blocks: vec![shell(), shell()],
            front: 0,
        }),
    };
    let mut bound = shell();
    bound.block.bound_to = Some(block(a));
    let mut owner_only = shell();
    owner_only.block.reach = phux_core::block::Reach::OwnerOnly;
    let revision = one.view().block(block(a)).unwrap().revision;
    let options = shell().options;
    let requests = [
        Request::open(&opening("acme.board", "board", ""), new_tab(), None),
        Request::open(&bound, new_tab(), None),
        Request::open(&owner_only, new_tab(), None),
        Request::open_tab(work, None, &two),
        Request::swap(block(a), block(b)),
        Request::place(block(a), PlaceAt::InsteadOf { block: block(b) }),
        Request::run_again(block(a), revision, Some(options)),
    ];
    for request in requests {
        let why = one.refused(&mut server, &request);
        assert_eq!(why, "not_on_this_server", "{request:?}");
    }
    let damaged = opening("phux.terminal", "command", "{");
    let damaged = Request::open(&damaged, new_tab(), None);
    assert_eq!(one.refused(&mut server, &damaged), "invalid");
    assert_eq!(server.heard, []);
}

#[test]
fn a_block_that_ended_runs_again() {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.make(
        work,
        phux_core::ResourceKind::Terminal,
        None,
        Some(phux_core::CreatePlacement::NewGroup),
        phux_core::ExitPolicy::Retain,
    );
    server.exits(a, 1);
    let mut one = Client::new(&server, work, 1);
    let old = one.view().block(block(a)).unwrap().clone();
    one.does(
        &mut server,
        &Request::run_again(block(a), old.revision, None),
    );
    let new = one.view().block(block(a)).unwrap();
    let run = new.run.as_ref().unwrap();
    assert!(run.id > old.run.unwrap().id && run.state.may_be_running());
    assert_eq!(one.tabs(), [vec![block(a)]]);
    let again = Request::run_again(block(a), old.revision, None);
    assert_eq!(one.refused(&mut server, &again), "changed");
    let stop = Request::stop(block(a), phux_core::block::RunId(1), false);
    assert_eq!(one.refused(&mut server, &stop), "not_the_current_run");
}

#[test]
fn a_command_is_asked_again_with_its_own_id_after_the_connection_broke() {
    let mut server = Server::new();
    let work = server.session("work");
    server.pane(work);
    let mut one = Client::new(&server, work, 1);
    let at = PlaceAt::NewTab {
        session: work,
        index: None,
        name: None,
    };
    one.ask(&Request::open(&shell(), at, None));
    // It arrived, and its answer did not.
    let sent = one.compat.outgoing();
    let [phux_client_core::blocks::compat1::Send1::Command { command, .. }] = &sent[..] else {
        panic!("{sent:?}");
    };
    server.answer(command);
    let count = server.org.resources().count();
    one.compat.lost();
    one.hear();
    assert_eq!(one.outcomes, []);

    one.compat.connected(crate::client::new_server());
    one.talk(&mut server);
    assert_eq!(one.outcomes.len(), 1);
    assert!(one.outcomes[0].result.is_ok());
    assert_eq!(server.org.resources().count(), count);

    // A close has no id of its own on every server, so nobody can say.
    let first = one.view().blocks().next().unwrap().key;
    let close = Request::close(phux_core::block::CloseTarget::Block(first), 0);
    one.fetch(&server);
    one.ask(&close);
    one.compat.lost();
    one.hear();
    assert_eq!(one.outcomes[1].result, Err(NotDone::Unknown));
}
