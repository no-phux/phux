//! What a client asks for, and how it hears what became of that.

use std::collections::{BTreeMap, BTreeSet};

use phux_client_core::blocks::{
    AskReply, NotAnAnswer, NotDone, OpenStack, OpenTab, Opening, Outcome, Own, Port as _, Request,
    SessionView, Then,
};
use phux_core::block::{Axis, CloseTarget, LayoutNode, Op, Opaque, RunId, Share, Side};
use phux_core::{Attrs, OperationId, Revision, SessionLifetime};
use serde_json::json;
use sha2::{Digest as _, Sha256};

use crate::cards::ask;
use crate::host::{Client, Host, SHELL, agent, at, new_tab, nowhere, shell};

fn opaque(bytes: &[u8]) -> Opaque {
    Opaque {
        format: "terminal.launch/1".into(),
        bytes: bytes.to_vec().into(),
    }
}

fn opening(bytes: &[u8]) -> Opening {
    Opening {
        options: opaque(bytes),
        ..shell()
    }
}

/// Send what an app asked and what is to follow, and let the client hear the
/// answer before or after the change.
fn then(host: &mut Host, client: &mut Client, request: &Request, then: Then, early: bool) {
    let operation = host.app_asks(request);
    client.own.asked(operation, then);
    if early {
        client.listen(host);
    }
    let outcome = host.outcomes.last().unwrap().clone();
    let view = client.mirror.view().unwrap();
    client.own.answered(view, &outcome);
    client.listen(host);
}

#[test]
fn a_block_an_app_opened_gets_the_keyboard_when_it_is_here() {
    for change_first in [false, true] {
        let (mut host, session, left) = Host::with_shell();
        let mut client = Client::new(&host, session);
        let split = Request::open(&shell(), at(left, Side::Right), None);
        then(&mut host, &mut client, &split, Then::Focus, change_first);
        let made = host.outcomes[0].result.as_ref().unwrap().blocks[0];
        assert_ne!(made.block, left);
        assert_eq!(client.focused(), Some(made.block));
        // Only once: the person may go elsewhere and stay there.
        client.focus(left);
        host.does(Request::rename_block(left, Some("x".to_owned())));
        client.listen(&host);
        assert_eq!(client.focused(), Some(left));
    }
}

#[test]
fn a_person_who_went_elsewhere_is_not_called_back() {
    let (mut host, session, left) = Host::with_shell();
    let other = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    let split = Request::open(&shell(), at(left, Side::Right), None);
    for show_tab in [false, true] {
        let operation = host.app_asks(&split);
        client.own.asked(operation, Then::Focus);
        if show_tab {
            let view = client.mirror.view().unwrap();
            assert!(client.own.show_tab(view, host.tab(other)));
        } else {
            client.focus(other);
        }
        let outcome = host.outcomes.last().unwrap().clone();
        client.own.answered(client.mirror.view().unwrap(), &outcome);
        client.listen(&host);
        assert_eq!(client.focused(), Some(other));
        client.focus(left);
    }
}

#[test]
fn a_new_tab_comes_up_with_the_block_in_front() {
    let (mut host, session, left) = Host::with_shell();
    let mut client = Client::new(&host, session);
    let stack = |front| {
        LayoutNode::Leaf(OpenStack {
            blocks: vec![shell(), shell()],
            front,
        })
    };
    let tab = OpenTab {
        name: None,
        locked: false,
        layout: LayoutNode::split(Axis::Row, Share::HALF, stack(1), stack(0)),
    };
    let request = Request::open_tab(session, None, &tab);
    then(&mut host, &mut client, &request, Then::Focus, false);
    let made = &host.outcomes[0].result.as_ref().unwrap().blocks;
    assert_eq!(client.focused(), Some(made[1].block));
    // One that joins a stack is itself what was asked for.
    let request = Request::open(&shell(), crate::host::with(left), None);
    then(&mut host, &mut client, &request, Then::Focus, true);
    let made = host.outcomes[1].result.as_ref().unwrap().blocks[0].block;
    assert_eq!(client.focused(), Some(made));
}

#[test]
fn what_another_request_made_does_not_get_the_keyboard() {
    let (mut host, session, left) = Host::with_shell();
    let mut client = Client::new(&host, session);
    host.app_asks(&Request::open(&shell(), at(left, Side::Right), None));
    let second = host.app_asks(&Request::open(&shell(), at(left, Side::Left), None));
    client.own.asked(second, Then::Focus);
    client.listen(&host);
    let outcomes = host.outcomes.clone();
    client
        .own
        .answered(client.mirror.view().unwrap(), &outcomes[0]);
    assert_eq!(client.focused(), Some(left));
    client
        .own
        .answered(client.mirror.view().unwrap(), &outcomes[1]);
    let made = outcomes[1].result.as_ref().unwrap().blocks[0].block;
    assert_eq!(client.focused(), Some(made));
}

#[test]
fn a_block_that_never_comes_is_not_waited_for() {
    let (mut host, session, left) = Host::with_shell();
    let mut client = Client::new(&host, session);
    let split = Request::open(&shell(), at(left, Side::Right), None);
    let operation = host.app_asks(&split);
    client.own.asked(operation, Then::Focus);
    let made = host.outcomes[0].result.as_ref().unwrap().blocks[0].block;
    host.does(Request::hide(made, session));
    let elsewhere = host.session("elsewhere");
    host.does(Request::place(made, new_tab(elsewhere)));
    client.listen(&host);
    let outcome = host.outcomes[0].clone();
    client.own.answered(client.mirror.view().unwrap(), &outcome);
    // It comes back much later, for another reason.
    host.does(Request::place(made, new_tab(session)));
    client.listen(&host);
    assert_eq!(client.focused(), Some(left));

    // The same when nobody knows what became of the request.
    let operation = host.app_asks(&split);
    client.own.asked(operation, Then::Focus);
    let unknown = Outcome {
        operation,
        result: Err(NotDone::Unknown),
    };
    client.own.answered(client.mirror.view().unwrap(), &unknown);
    client.listen(&host);
    assert_eq!(client.focused(), Some(left));
}

#[test]
fn a_block_someone_named_is_waited_for() {
    let (mut host, session, left) = Host::with_shell();
    let mut client = Client::new(&host, session);
    let coming = host.open(SHELL, at(left, Side::Right));
    let view = client.mirror.view().unwrap();
    client.own.focus_when_here(view, coming);
    assert_eq!(client.focused(), Some(left));
    client.listen(&host);
    assert_eq!(client.focused(), Some(coming));
    // One that is here gets it at once.
    let view = client.mirror.view().unwrap();
    client.own.focus_when_here(view, left);
    assert_eq!(client.focused(), Some(left));
}

#[test]
fn a_refused_divider_goes_back_and_a_taken_one_is_let_go() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let mut client = Client::new(&host, session);
    let share = |client: &Client| match client.screen().layout {
        LayoutNode::Split(split) => split.share.get(),
        LayoutNode::Leaf(_) => 0,
    };
    let part = Share::new(7000).unwrap();
    // Refused: one of the two is in another tab for the server by now.
    client
        .own
        .set_divider(client.mirror.view().unwrap(), left, right, part);
    let nonsense = Request::divider(left, left, part);
    let operation = host.app_asks(&nonsense);
    client.own.asked(operation, Then::Divider(right, left));
    assert_eq!(share(&client), 7000);
    let refused = host.outcomes[0].clone();
    assert!(matches!(refused.result, Err(NotDone::Refused(_))));
    client.own.answered(client.mirror.view().unwrap(), &refused);
    assert_eq!(share(&client), 5000);
    // Done, and moved on by someone else before this client looked.
    client
        .own
        .set_divider(client.mirror.view().unwrap(), left, right, part);
    let operation = host.app_asks(&Request::divider(left, right, part));
    client.own.asked(operation, Then::Divider(left, right));
    let done = host.outcomes[1].clone();
    client.own.answered(client.mirror.view().unwrap(), &done);
    assert_eq!(share(&client), 7000);
    host.does(Request::divider(left, right, Share::new(2000).unwrap()));
    let _ = client.mirror.missed();
    client.read(&host);
    assert_eq!(share(&client), 2000);
}

/// Each step is asked for before the one before it is answered.
#[test]
fn a_divider_moved_there_and_back_does_not_follow_its_own_steps() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let mut client = Client::new(&host, session);
    let share = |client: &Client| match client.screen().layout {
        LayoutNode::Split(split) => split.share.get(),
        LayoutNode::Leaf(_) => 0,
    };
    let steps = [6000, 7000, 6000].map(|share| Share::new(share).unwrap());
    let ask = |client: &mut Client, host: &mut Host, to| {
        let view = client.mirror.view().unwrap();
        client.own.set_divider(view, left, right, to);
        let operation = host.app_asks(&Request::divider(left, right, to));
        client.own.asked(operation, Then::Divider(left, right));
    };
    for to in steps {
        ask(&mut client, &mut host, to);
    }
    let sent = host.sent[&session].clone();
    for (update, outcome) in sent[client.heard..].iter().zip(host.outcomes.clone()) {
        let _ = client.mirror.update(update.clone());
        client.settle();
        assert_eq!(share(&client), 6000);
        client.own.answered(client.mirror.view().unwrap(), &outcome);
        assert_eq!(share(&client), 6000);
    }
    client.heard = sent.len();
    // From then on it is where others put it, also when the last answer was
    // lost with the connection.
    host.does(Request::divider(left, right, Share::new(2000).unwrap()));
    client.listen(&host);
    assert_eq!(share(&client), 2000);
    ask(&mut client, &mut host, steps[0]);
    client.own.set_client(Some(2));
    client.listen(&host);
    host.does(Request::divider(left, right, Share::new(3000).unwrap()));
    client.listen(&host);
    assert_eq!(share(&client), 3000);
}

#[test]
fn the_options_go_beside_the_request_in_order_and_are_never_printed() {
    let (mut host, session, _) = Host::with_shell();
    let stack = |blocks: &[&[u8]]| {
        LayoutNode::Leaf(OpenStack {
            blocks: blocks.iter().map(|bytes| opening(bytes)).collect(),
            front: 0,
        })
    };
    let lower = LayoutNode::split(Axis::Column, Share::HALF, stack(&[b"c"]), stack(&[b"d"]));
    let tab = OpenTab {
        name: Some("api".to_owned()),
        locked: true,
        layout: LayoutNode::split(Axis::Row, Share::HALF, stack(&[b"a", b"b"]), lower),
    };
    let one = OpenTab::of(opening(b"secret"));
    let (name, attrs) = ("new".to_owned(), Attrs::default());
    let lifetime = SessionLifetime::Persistent;
    let make = Request::create_session(name.clone(), lifetime, attrs.clone(), &[tab.clone(), one]);
    let sent: Vec<_> = make.options().iter().map(|o| o.bytes.to_vec()).collect();
    assert_eq!(sent, [&b"a"[..], b"b", b"c", b"d", b"secret"]);
    let Op::SessionCreate { tabs, .. } = make.op() else {
        panic!("{make:?}");
    };
    let blocks = tabs.iter().flat_map(|tab| tab.layout.leaves());
    let digests: Vec<_> = blocks
        .flat_map(|stack| &stack.blocks)
        .map(|block| block.options_digest)
        .collect();
    let expected: Vec<[u8; 32]> = sent.iter().map(|b| Sha256::digest(b).into()).collect();
    assert_eq!(digests, expected);
    let secret = format!("{:?}", b"secret");
    assert!(!format!("{make:?}").contains(&secret[1..secret.len() - 1]));

    host.app_asks(&make);
    let done = host.outcomes[0].result.clone().unwrap();
    assert_eq!((done.blocks.len(), done.tabs.len()), (5, 2));
    // Ensuring it finds it as it is.
    host.app_asks(&Request::ensure_session(name, lifetime, attrs, &[]));
    let found = host.outcomes[1].result.clone().unwrap();
    assert_eq!(found.session, done.session);
    host.app_asks(&Request::open_tab(session, Some(0), &tab));
    let opened = host.outcomes[2].result.clone().unwrap();
    let view = SessionView::new(host.read(session).unwrap());
    let first = view.tabs().next().unwrap();
    assert_eq!((first.key, first.locked), (opened.tabs[0], true));
}

#[test]
fn the_other_requests_say_what_they_are_called() {
    let (host, session, block) = Host::with_shell();
    let run = host.model.block(block).unwrap().run.as_ref().unwrap().id;
    let revision = Revision::FIRST;
    let again = Request::run_again(block, revision, Some(opaque(b"x")));
    assert_eq!(again.options(), [opaque(b"x")]);
    let digest: [u8; 32] = Sha256::digest(b"x").into();
    let expected = Op::RunAgain {
        block,
        expected: revision,
        options_digest: Some(digest),
    };
    assert_eq!(*again.op(), expected);
    let same = Request::run_again(block, revision, None);
    assert_eq!(same.options(), []);
    let force = true;
    let stop = Op::StopRun { block, run, force };
    assert_eq!(*Request::stop(block, RunId(1), force).op(), stop);
    let accept = Op::SessionAccept {
        session,
        expected: revision,
    };
    assert_eq!(*Request::accept_session(session, revision).op(), accept);
    let project = Some("api".to_owned());
    let link = Request::set_project(session, project.clone());
    assert_eq!(*link.op(), Op::SessionSetProject { session, project });
}

#[test]
fn a_close_says_what_to_undo() {
    let (mut host, _, shell) = Host::with_shell();
    let target = CloseTarget::Tab(host.tab(shell));
    let first = host.app_asks(&Request::close(target, 5000));
    let again = host.app_asks(&Request::close(target, 5000));
    assert_ne!(first, again);
    // It was closing already, so the first is the one to undo.
    let closing = host.outcomes[1].result.as_ref().unwrap().closing.unwrap();
    assert_eq!(closing.close, first);
    host.does(Request::undo_close(Some(closing.close)));
}

#[test]
fn an_answer_fits_the_question() {
    let (mut host, session, _) = Host::with_shell();
    let block = host.open_block(agent("helper"), nowhere(session));
    let of = |form: serde_json::Value| {
        let mut question = ask("q");
        question.form = serde_json::from_value(form).unwrap();
        question.revision = 4;
        question
    };
    let takes = |form: &serde_json::Value, reply: AskReply| of(form.clone()).answer(block, reply);
    let yes = AskReply::Confirm(true);
    let sent = takes(&json!("confirm"), yes.clone()).unwrap();
    assert_eq!((sent.block, &*sent.ask, sent.revision), (block, "q", 4));
    host.answer(OperationId::from_bytes([1; 16]), &sent)
        .unwrap();
    assert_eq!(takes(&json!("sketch"), yes.clone()), Err(NotAnAnswer));
    let mut closed = of(json!("confirm"));
    closed.answerable = false;
    assert_eq!(closed.answer(block, yes.clone()), Err(NotAnAnswer));

    let choice = |many: bool, custom: bool| {
        let option = |id| json!({"id": id, "label": id, "note": null});
        let options = [option("a"), option("b")];
        json!({"choice": {"options": options, "many": many, "custom": custom}})
    };
    let pick = |ids: &[&str], custom: Option<&str>| AskReply::Choice {
        chosen: ids
            .iter()
            .map(|id| (*id).to_owned())
            .collect::<BTreeSet<_>>(),
        custom: custom.map(str::to_owned),
    };
    let cases = [
        (choice(false, false), pick(&["a"], None), true),
        (choice(false, false), pick(&["c"], None), false),
        (choice(false, false), pick(&["a", "b"], None), false),
        (choice(false, false), pick(&[], None), false),
        (choice(false, false), pick(&[], Some("other")), false),
        (choice(false, true), pick(&[], Some("other")), true),
        (choice(true, true), pick(&["a", "b"], Some("too")), true),
        (choice(true, false), pick(&[], None), false),
        (
            json!({"text": {"multiline": false}}),
            AskReply::Text("a\nb".to_owned()),
            false,
        ),
        (
            json!({"text": {"multiline": true}}),
            AskReply::Text("a\nb".to_owned()),
            true,
        ),
        (
            json!({"fields": {"schema": "{}"}}),
            AskReply::Fields(json!({"a": 1})),
            true,
        ),
        (
            json!({"fields": {"schema": "{}"}}),
            AskReply::Fields(json!(1)),
            false,
        ),
        (json!("confirm"), AskReply::Text("yes".to_owned()), false),
    ];
    for (form, reply, fits) in cases {
        assert_eq!(takes(&form, reply).is_ok(), fits, "{form}");
    }
    let item = |id| json!({"id": id, "title": id, "form": "confirm"});
    let several = json!({"several": {"items": [item("a"), item("b")]}});
    let replies = |ids: &[&str]| {
        let all = ids.iter().map(|id| ((*id).to_owned(), yes.clone()));
        AskReply::Several(all.collect::<BTreeMap<_, _>>())
    };
    assert!(takes(&several, replies(&["a", "b"])).is_ok());
    assert!(takes(&several, replies(&["a"])).is_err());
    assert!(takes(&several, replies(&["a", "c"])).is_err());
    assert!(takes(&several, replies(&["a", "b", "c"])).is_err());
    // It may be a password.
    let typed = takes(
        &json!({"text": {"multiline": false}}),
        AskReply::Text("hunter2".into()),
    );
    assert!(!format!("{typed:?}").contains("hunter2"));
    let text = serde_json::to_value(pick(&["a"], None)).unwrap();
    assert_eq!(text, json!({"choice": {"chosen": ["a"], "custom": null}}));
}

#[test]
fn what_a_client_chose_comes_back_after_a_restart() {
    let (mut host, session, left) = Host::with_shell();
    let right = host.open(SHELL, at(left, Side::Right));
    let other = host.open(SHELL, new_tab(session));
    let mut client = Client::new(&host, session);
    client.focus(right);
    client.own.zoom(client.mirror.view().unwrap(), true);
    client.focus(other);
    let text = serde_json::to_string(&client.own).unwrap();
    let mut back: Own = serde_json::from_str(&text).unwrap();
    // A number is only good while connected.
    back.set_client(Some(1));
    assert_eq!(back, client.own);
    let there = back.screen_in(client.view(), host.tab(left)).unwrap();
    assert_eq!((there.focus, there.zoomed), (right, true));
    // One written by an older build lacks what came later.
    let bare: Own = serde_json::from_str("{}").unwrap();
    assert_eq!(bare, Own::new(None));
}
