//! Questions, and what a person has not looked at.

use phux_client_core::blocks::compat1::{Secret, Send1};
use phux_client_core::blocks::{
    AskReply, Happened, News, NotDone, Port as _, Showing, Told, Unseen, questions,
};
use phux_core::Stamp;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{AgentEvent, RESOURCE_ASKED_KEY, RESOURCE_UNSEEN_KEY};

use crate::client::{Client, block};
use crate::server::Server;

fn asked(id: &str, question: &str, suggestions: &[&str]) -> AgentEvent {
    AgentEvent::Asked {
        id: id.to_owned(),
        question: question.to_owned(),
        suggestions: suggestions.iter().map(|s| (*s).to_owned()).collect(),
        elapsed_seconds: None,
        resource: None,
    }
}

fn scene() -> (Server, Client, phux_core::ResourceKey, ResourceId) {
    let mut server = Server::new();
    let work = server.session("work");
    let a = server.pane(work);
    let one = Client::new(&server, work, 1);
    let pane = server.handle(a);
    (server, one, a, pane)
}

#[test]
fn a_question_is_answered_once_and_only_while_it_waits() {
    let (_, mut one, a, pane) = scene();
    let mut told = Told::new();
    one.mirror.news(&mut told);
    one.compat
        .event(&pane, &asked("q1", "Go on?", &["yes", "no"]));
    one.hear();
    one.matches_a_fresh_read();
    let found = questions(one.view());
    assert_eq!(found.len(), 1);
    assert!(matches!(
        &one.mirror.news(&mut told)[..],
        [News::Asked { ask, .. }] if ask == "q1"
    ));
    assert_eq!(one.host.view().unwrap().needs_you(), 1);

    let ask = one.view().live_of(block(a)).unwrap().asks[0].clone();
    let reply = AskReply::Choice {
        chosen: ["2".to_owned()].into(),
        custom: None,
    };
    let answer = ask.answer(block(a), reply).unwrap();
    let operation = one.operation();
    one.compat.answer(operation, &answer).unwrap();
    let sent = one.compat.outgoing();
    let expected = Send1::Answer {
        operation,
        pane: pane.clone(),
        ask: "q1".to_owned(),
        text: Secret("no".to_owned()),
    };
    assert_eq!(sent, [expected]);
    assert!(!format!("{sent:?}").contains("no\""));
    one.compat.typed(operation, Some(Ok(())));
    one.compat.metadata(&pane, RESOURCE_ASKED_KEY, None);
    one.hear();
    assert!(one.outcomes[0].result.is_ok());
    assert_eq!(questions(one.view()).len(), 0);

    // The same words under the same id are another question by now.
    let operation = one.operation();
    one.compat.answer(operation, &answer).unwrap();
    one.compat
        .event(&pane, &asked("q1", "Go on?", &["yes", "no"]));
    one.compat
        .event(&pane, &asked("q1", "Delete all?", &["yes", "no"]));
    let operation = one.operation();
    one.compat.answer(operation, &answer).unwrap();
    one.hear();
    assert_eq!(one.compat.outgoing(), []);
    for outcome in &one.outcomes[1..] {
        let Err(NotDone::Refused(why)) = &outcome.result else {
            panic!("{outcome:?}");
        };
        assert_eq!(why.reason, "too_late");
    }
}

#[test]
fn an_answer_on_its_way_is_never_sent_again() {
    let (_, mut one, a, pane) = scene();
    one.compat.event(&pane, &asked("q", "Name?", &[]));
    one.hear();
    let ask = one.view().live_of(block(a)).unwrap().asks[0].clone();
    let answer = ask.answer(block(a), AskReply::Text("x".to_owned()));
    let operation = one.operation();
    one.compat.answer(operation, &answer.unwrap()).unwrap();
    assert_eq!(one.compat.outgoing().len(), 1);
    one.compat.lost();
    one.compat.connected(crate::client::new_server());
    assert_eq!(one.compat.outgoing(), []);
    one.compat.typed(operation, Some(Ok(())));
    let told = one.compat.told();
    assert!(matches!(
        &told[..],
        [phux_client_core::blocks::compat1::Told1::Outcome(outcome)]
            if outcome.result == Err(NotDone::Unknown)
    ));
}

/// The title is where some programs ask, and no title then.
#[test]
fn a_question_in_the_title_goes_with_it() {
    let (_, mut one, a, pane) = scene();
    let title = |one: &mut Client, title: &str| {
        let title = title.to_owned();
        one.compat.event(&pane, &AgentEvent::TitleChanged { title });
        one.hear();
        let live = one.view().live_of(block(a)).unwrap().clone();
        (live.status.unwrap().title, live.asks)
    };
    assert_eq!(title(&mut one, "vim").0.as_deref(), Some("vim"));
    let (name, asks) = title(&mut one, "phux-ask[k]:Sure?");
    assert_eq!((name.as_deref(), asks.len()), (Some("vim"), 1));
    assert!(asks[0].exact && asks[0].answerable);
    let (_, asks) = title(&mut one, "phux-ask:Sure?");
    assert!(!asks[0].answerable, "an answer could reach another one");
    let (name, asks) = title(&mut one, "zsh");
    assert_eq!((name.as_deref(), asks.len()), (Some("zsh"), 0));
}

#[test]
fn a_mark_has_a_time_only_when_it_came_while_this_client_listened() {
    let (_, mut one, a, pane) = scene();
    let mut told = Told::new();
    let key = RESOURCE_UNSEEN_KEY;
    let unseen = |one: &Client| one.view().live_of(block(a)).unwrap().unseen.clone();
    one.compat.metadata(&pane, key, Some(b"finished"));
    one.hear();
    let what = Happened::Finished.into();
    let since = Stamp(0);
    assert_eq!(unseen(&one), Some(Unseen { what, since }));
    assert_eq!(one.mirror.news(&mut told), []);
    assert_eq!(one.host.view().unwrap().unseen(), 1);

    // Read, with the time that was read. Nothing happened since.
    one.compat.seen(&[(block(a), Stamp(0))]).unwrap();
    let delete = Send1::Delete {
        pane: pane.clone(),
        key,
    };
    assert_eq!(one.compat.outgoing(), [delete]);
    one.compat.metadata(&pane, key, Some(b"seen"));
    one.hear();
    assert_eq!(unseen(&one), None);

    one.compat.clock(Stamp(2_000));
    one.compat.metadata(&pane, key, Some(b"finished"));
    one.hear();
    let at = Stamp(2_000);
    let news = one.mirror.news(&mut told);
    assert_eq!(
        news,
        [News::Finished {
            block: block(a),
            at
        }]
    );
    // What it read before is old by now.
    one.compat.seen(&[(block(a), Stamp(0))]).unwrap();
    assert_eq!(one.compat.outgoing(), []);
}

#[test]
fn a_pane_is_told_when_a_person_looks_and_when_no_more() {
    let (mut server, mut one, a, pane) = scene();
    let b = server.pane(one.session);
    one.sync(&server);
    let show = |one: &mut Client, visible: &[phux_core::ResourceKey]| {
        let showing = Showing {
            session: one.session,
            tab: None,
            block: None,
            zoomed: false,
            visible: visible.iter().copied().map(block).collect(),
        };
        one.compat.showing(&showing).unwrap();
        let sent = one.compat.outgoing().into_iter();
        let sent = sent.map(|send| match send {
            Send1::Set { pane, value, .. } => (pane, value),
            other => panic!("{other:?}"),
        });
        sent.collect::<Vec<_>>()
    };
    assert_eq!(show(&mut one, &[a]), [(pane.clone(), "true")]);
    assert_eq!(show(&mut one, &[a]), []);
    let other = server.handle(b);
    let both = [(pane, "false"), (other.clone(), "true")];
    assert_eq!(show(&mut one, &[b]), both);
    // It ends with the connection, so it is said again.
    one.compat.connected(crate::client::new_server());
    assert_eq!(show(&mut one, &[b]), [(other, "true")]);
}
