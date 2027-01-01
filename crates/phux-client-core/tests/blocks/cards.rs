//! Blocks nobody here can draw, and agents without a terminal.

use phux_client_core::blocks::{
    Action, Activity, Ask, AskForm, Card, ClientRef, Down, DownWhy, Holder, InputLease, Live,
    SessionView, Size, SizeOwner, State, Status, card, questions, rows,
};
use phux_core::block::{Block, Home, NewBlock, Open, Outcome, RunId, Side};
use serde_json::json;

use crate::host::{Client, Host, SHELL, agent, at, here, new_block, nowhere};

pub fn says(title: &str) -> Status {
    Status {
        title: Some(title.to_owned()),
        activity: Activity::Working.into(),
        directory: None,
        progress: None,
        note: Some("two files left".to_owned()),
        detail: None,
    }
}

pub fn ask(title: &str) -> Ask {
    Ask {
        id: title.to_owned(),
        revision: 1,
        title: title.to_owned(),
        body: None,
        form: AskForm::Confirm.into(),
        open_in: None,
        answerable: true,
        answer_by: Open::Known(phux_client_core::blocks::AnswerBy::Person),
        until: None,
        exact: true,
    }
}

fn card_of(host: &Host, key: phux_core::block::BlockKey) -> Card {
    let session = host.model.block(key).unwrap().session;
    card(&SessionView::new(host.read(session).unwrap()), key)
}

#[test]
fn a_block_from_a_creator_this_client_has_never_heard_of_shows_a_card() {
    let (mut host, session, shell) = Host::with_shell();
    let board = host.open_block(agent("board"), at(shell, Side::Right));
    host.now(board, |live| live.status = Some(says("Sprint 12")));
    let client = Client::new(&host, session);
    // It keeps its spot, in lists and on screen.
    assert_eq!(client.screen().drawn(), [shell, board]);
    assert_eq!(rows(client.view()).len(), 2);
    assert_eq!(
        card(client.view(), board),
        Card {
            block: board,
            title: "board".to_owned(),
            made_by: "acme.helper-bot / plain".to_owned(),
            number: Some("@2".to_owned()),
            state: State::Running(Activity::Working.into()),
            note: Some("two files left".to_owned()),
            started_by: "you".to_owned(),
            actions: vec![Action::Rename, Action::Move, Action::Close],
        }
    );
}

#[test]
fn an_agent_with_no_terminal_is_a_row_and_can_ask() {
    let (mut host, session, shell) = Host::with_shell();
    let alone = host.open_block(agent("reviewer"), nowhere(session));
    let hooked = NewBlock {
        runs_in: Some(here(shell)),
        ..agent("fixer")
    };
    let hooked = host.open_block(hooked, nowhere(session));
    host.now(alone, |live| live.asks.push(ask("merge?")));
    let mut client = Client::new(&host, session);
    let found: Vec<_> = rows(client.view())
        .into_iter()
        .map(|row| (row.block, row.seen_in, row.needs_you, row.converses))
        .collect();
    let expected = [
        (shell, None, false, false),
        (alone, None, true, true),
        (hooked, Some(shell), false, true),
    ];
    assert_eq!(found, expected);
    let asked = |client: &Client| -> Vec<_> {
        let all = questions(client.view()).into_iter();
        all.map(|q| (q.block, q.ask.title.clone())).collect()
    };
    assert_eq!(asked(&client), [(alone, "merge?".to_owned())]);
    let hidden = host.open(SHELL, crate::host::with(shell));
    let behind = rows(&SessionView::new(host.read(session).unwrap()));
    let behind: Vec<_> = behind.iter().map(|row| (row.block, row.behind)).collect();
    assert_eq!(behind[..2], [(shell, false), (hidden, true)]);
    client.listen(&host);
    let actions = card(client.view(), alone).actions;
    assert_eq!(actions[0], Action::Answer);
    host.now(alone, |live| {
        live.down = Some(Down {
            why: DownWhy::CreatorAway.into(),
            note: None,
            again: None,
        });
    });
    // In a tab it is still one.
    let mut placed = host.read(session).unwrap();
    let row = placed.blocks.iter_mut().find(|row| row.block.key == shell);
    row.unwrap().block.facts.converses = true;
    assert!(rows(&SessionView::new(placed))[0].converses);
    // Nobody is there to take an answer.
    assert_eq!(card_of(&host, alone).actions[0], Action::Rename);
    host.now(alone, |live| live.down = None);
    client.listen(&host);
    // Nor is an answer offered that would not be taken.
    host.now(alone, |live| live.asks[0].answerable = false);
    assert_eq!(card_of(&host, alone).actions[0], Action::Rename);
    host.now(alone, |live| live.asks[0].answerable = true);
    client.listen(&host);
    // It can be opened, and a second question keeps its place in the order.
    client.focus(alone);
    assert_eq!(client.focused(), Some(alone));
    host.now(alone, |live| live.asks.push(ask("deploy?")));
    host.now(alone, |live| live.asks[0].revision = 2);
    client.listen(&host);
    assert_eq!(questions(client.view())[0].ask.revision, 2);
    assert_eq!(asked(&client).len(), 2);
    host.now(alone, |live| drop(live.asks.remove(0)));
    client.listen(&host);
    assert_eq!(asked(&client), [(alone, "deploy?".to_owned())]);
}

#[test]
fn needing_a_person_is_said_or_asked() {
    let (mut host, session, shell) = Host::with_shell();
    let needs = |host: &Host| rows(&SessionView::new(host.read(session).unwrap()))[0].needs_you;
    assert!(!needs(&host));
    host.now(shell, |live| live.status = Some(says("busy")));
    assert!(!needs(&host));
    host.now(shell, |live| {
        live.status.as_mut().unwrap().activity = Activity::NeedsYou.into();
    });
    assert!(needs(&host));
}

#[test]
fn only_an_answer_someone_would_take_is_offered() {
    let mut one = ask("ok?");
    assert!(one.takes_answer(true) && !one.takes_answer(false));
    one.answer_by = Open::Known(phux_client_core::blocks::AnswerBy::Anyone);
    assert!(one.takes_answer(false));
    one.answer_by = Open::Unknown(json!("a_committee"));
    assert!(one.takes_answer(true) && !one.takes_answer(false));
    one.answerable = false;
    assert!(!one.takes_answer(true));
    let item = json!({"id": "a", "title": "A", "form": "sketch"});
    for form in [json!("sketch"), json!({"several": {"items": [item]}})] {
        let mut unknown = ask("draw it");
        unknown.form = serde_json::from_value(form).unwrap();
        assert!(!unknown.takes_answer(true));
    }
}

#[test]
fn every_state_says_what_still_works() {
    use Action::{Close, Move, Reconnect, Rename, RunAgain, Type, UndoClose};
    let (mut host, session, shell) = Host::with_shell();
    let seen = |host: &Host| {
        let card = card_of(host, shell);
        (card.state.words(), card.actions)
    };
    let always = [Rename, Move, Close];
    assert_eq!(seen(&host), ("starting".to_owned(), always.to_vec()));
    host.report(phux_core::block::Op::RunStarted {
        block: shell,
        run: RunId(1),
        generation: phux_core::block::CreatorGeneration(3),
        proc: None,
    });
    let typing = [vec![Type], always.to_vec()].concat();
    assert_eq!(seen(&host), ("running".to_owned(), typing));
    host.now(shell, |live| {
        live.down = Some(Down {
            why: DownWhy::CreatorAway.into(),
            note: Some("Open the app".to_owned()),
            again: None,
        });
    });
    let away = ("its creator is not running".to_owned(), always.to_vec());
    assert_eq!(seen(&host), away);
    assert_eq!(card_of(&host, shell).note.as_deref(), Some("Open the app"));
    host.now(shell, |live| {
        live.down.as_mut().unwrap().why = Open::Unknown(json!("on_strike"));
    });
    assert_eq!(seen(&host).0, "not available");
    host.now(shell, |live| live.down = None);

    let mut read = host.read(session).unwrap();
    let show = |block: Block| {
        let mut read = host.read(session).unwrap();
        read.blocks[0].block = block;
        let card = card(&SessionView::new(read), shell);
        (card.state.words(), card.actions)
    };
    let mut ended = read.blocks.remove(0).block;
    let mut old = ended.clone();
    let mut newer = ended.clone();
    let run = ended.run.as_mut().unwrap();
    run.state = phux_core::block::RunState::Ended;
    run.outcome = Some(Outcome::Exited { code: 2 }.into());
    let again = [vec![RunAgain], always.to_vec()].concat();
    assert_eq!(show(ended.clone()), ("ended with code 2".to_owned(), again));
    let mut read = host.read(session).unwrap();
    read.blocks[0].block = ended.clone();
    let over = ended;
    let mut without = |why: DownWhy| {
        read.blocks[0].live.down = Some(Down {
            why: why.into(),
            note: None,
            again: None,
        });
        card(&SessionView::new(read.clone()), shell).actions
    };
    assert_eq!(without(DownWhy::NotInstalled), always);
    // Why it ended is still said when its creator has left, but not in place of
    // what keeps it from being started again.
    for (why, note) in [
        (DownWhy::CreatorAway, "two files left"),
        (DownWhy::NotInstalled, "it left"),
    ] {
        let mut read = host.read(session).unwrap();
        read.blocks[0].block = over.clone();
        read.blocks[0].live.status = Some(says("busy"));
        read.blocks[0].live.down = Some(Down {
            why: why.into(),
            note: Some("it left".to_owned()),
            again: None,
        });
        let card = card(&SessionView::new(read), shell);
        assert_eq!(card.note.as_deref(), Some(note));
    }
    // The server starts it.
    assert_eq!(without(DownWhy::CreatorAway)[0], RunAgain);
    (old.run, old.facts.controllable) = (None, false);
    old.facts.can_run_again = false;
    old.home = Home::Unmatched {
        host_name: "studio".to_owned(),
        old_id: 4,
    };
    let reconnect = [vec![Reconnect], always.to_vec()].concat();
    assert_eq!(show(old), ("not connected to studio".to_owned(), reconnect));
    newer.needs.insert("telepathy".to_owned());
    assert_eq!(show(newer).1, [Close]);

    host.does(phux_client_core::blocks::Request::close(
        phux_core::block::CloseTarget::Block(shell),
        5000,
    ));
    assert_eq!(seen(&host), ("closing".to_owned(), vec![UndoClose]));
    let nobody = phux_core::block::BlockKey::from_bytes([9; 16]);
    let hidden = card(&SessionView::new(host.read(session).unwrap()), nobody);
    assert_eq!((hidden.state, hidden.actions), (State::Unseen, vec![]));
}

#[test]
fn a_card_says_who_started_a_block() {
    let (mut host, session, shell) = Host::with_shell();
    let made = host.open(SHELL, at(shell, Side::Right));
    host.does(phux_client_core::blocks::Request::rename_block(
        shell,
        Some("lead".to_owned()),
    ));
    let by = |who: serde_json::Value| {
        let mut read = host.read(session).unwrap();
        let row = read.blocks.iter_mut().find(|row| row.block.key == made);
        row.unwrap().block.started_by = serde_json::from_value(who).unwrap();
        card(&SessionView::new(read), made).started_by
    };
    let block = |host, key| json!({"block": {"host": host, "block": key}});
    let who = |party, evidence: &str, label: Option<&str>| json!({"party": party, "evidence": evidence, "label": label});
    let lead = block(crate::host::HOST, shell);
    assert_eq!(by(who(lead.clone(), "issued", Some("old name"))), "lead");
    assert_eq!(by(who(lead, "unconfirmed", None)), "lead (not confirmed)");
    let far = block(crate::host::FAR, shell);
    assert_eq!(by(who(far.clone(), "issued", Some("old name"))), "old name");
    assert_eq!(by(who(far, "issued", None)), "another block");
    let person = json!({"outside": {"creator": "acme.chat", "id": "u-7", "kind": "person"}});
    assert_eq!(by(who(person.clone(), "imported", Some("Anna"))), "Anna");
    assert_eq!(by(who(person, "imported", None)), "u-7");
    assert_eq!(by(who(json!("unknown"), "imported", None)), "unknown");
    assert_eq!(by(who(json!("unknown"), "unconfirmed", None)), "unknown");
    let newer = json!({"committee": {"of": 3}});
    assert_eq!(by(who(newer, "issued", Some("The board"))), "The board");
}

#[test]
fn a_title_is_never_made_up_from_a_number() {
    let (mut host, session, _) = Host::with_shell();
    let loose = host.open_block(new_block(SHELL), nowhere(session));
    assert_eq!(card_of(&host, loose).title, "plain");
    host.now(loose, |live| live.status = Some(says("vim")));
    assert_eq!(card_of(&host, loose).title, "vim");
    host.does(phux_client_core::blocks::Request::rename_block(
        loose,
        Some("2024".to_owned()),
    ));
    assert_eq!(card_of(&host, loose).title, "2024");
}

/// What the server sends, down to the names of the fields.
#[test]
fn live_facts_read_from_what_a_server_sends() {
    let status: Status = serde_json::from_value(json!({
        "title": null, "directory": "/tmp", "activity": "pondering",
        "progress": {"done": 1, "total": null, "eta": 9}, "note": null, "mood": "good",
    }))
    .unwrap();
    assert_eq!(status.activity, Open::Unknown(json!("pondering")));
    let bare = json!({"title": null, "directory": null, "progress": null, "note": null});
    let bare: Status = serde_json::from_value(bare).unwrap();
    assert_eq!(bare.activity, Activity::Unknown.into());
    let client = json!({"id": 4, "name": "phone"});
    let size: SizeOwner = serde_json::from_value(json!({
        "size": {"width": 80, "height": 24, "unit": "cells", "cell": [8, 16]},
        "owner": client, "pinned": false, "waiting": [client],
    }))
    .unwrap();
    let phone = ClientRef {
        id: 4,
        name: "phone".to_owned(),
    };
    let cells = phux_client_core::blocks::SizeUnit::Cells.into();
    let eighty = Size {
        width: 80,
        height: 24,
        unit: cells,
        cell: Some((8, 16)),
    };
    assert_eq!((size.owner, size.size), (Some(phone), eighty));
    let lease: InputLease = serde_json::from_value(json!({
        "holder": client, "until": 5,
        "by": {"party": "unknown", "evidence": "issued", "label": null},
    }))
    .unwrap();
    assert_eq!(lease.holder.id, 4);
    let ask: Ask = serde_json::from_value(json!({
        "id": "q1", "revision": 3, "title": "Which?", "body": null, "answerable": true,
        "form": {"choice": {"options": [{"id": "a", "label": "A", "note": null}],
            "many": false, "custom": true}},
        "open_in": "https://example.com", "until": null, "exact": true,
    }))
    .unwrap();
    assert!(ask.takes_answer(true) && !ask.takes_answer(false));
    let down: Down =
        serde_json::from_value(json!({"why": "overloaded", "note": null, "again": 7})).unwrap();
    assert_eq!(down.why, DownWhy::Overloaded.into());
}

#[test]
fn a_client_knows_itself_from_its_other_windows() {
    let us = |id| ClientRef {
        id,
        name: "desktop".to_owned(),
    };
    let size = |owner| SizeOwner {
        size: Size {
            width: 80,
            height: 24,
            unit: phux_client_core::blocks::SizeUnit::Cells.into(),
            cell: None,
        },
        owner,
        pinned: false,
        waiting: Vec::new(),
    };
    let mut live = Live::default();
    assert_eq!(live.sized_by(Some(4)), Holder::Nobody);
    assert_eq!(live.typed_by(Some(4)), Holder::Nobody);
    live.size = Some(size(None));
    assert_eq!(live.sized_by(Some(4)), Holder::Nobody);
    live.size = Some(size(Some(us(4))));
    assert_eq!(live.sized_by(Some(4)), Holder::Us);
    assert_eq!(live.sized_by(Some(5)), Holder::Other(&us(4)));
    assert_eq!(live.sized_by(None), Holder::Other(&us(4)));
}
