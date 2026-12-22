//! Blocks that left, and which of them are news.

use phux_client_core::blocks::{
    At, Change, Heard, LeftWhy, MOST_LEFT, Mirror, News, Request, SessionView, Step, Told,
};
use phux_core::Stamp;
use phux_core::block::{BlockKey, CloseTarget, CreatorGeneration, Op, Open, Outcome, RunId, Side};
use serde_json::json;

use crate::cards::says;
use crate::host::{Client, Host, SHELL, agent, at, new_block, new_tab, nowhere};
use crate::news::{ends, news};

fn gone(news: &[News]) -> Vec<(BlockKey, Open<LeftWhy>)> {
    let gone = news.iter().map(|news| match news {
        News::Gone(left) => (left.block, left.why.clone()),
        other => panic!("{other:?}"),
    });
    gone.collect()
}

#[test]
fn a_block_that_is_gone_is_news_only_when_nobody_asked() {
    for gap in [false, true] {
        let (mut host, session, left) = Host::with_shell();
        let mut open = |id: &str| host.open_block(agent(id), nowhere(session));
        let [died, done, busy, back] = ["died", "done", "busy", "back"].map(&mut open);
        let closed = host.open(SHELL, at(left, Side::Right));
        let moved = host.open(SHELL, at(left, Side::Right));
        let exited = host.open(SHELL, at(left, Side::Right));
        let crashed = host.open(SHELL, at(left, Side::Right));
        host.now(busy, |live| live.status = Some(says("halfway")));
        let elsewhere = host.session("elsewhere");
        let (mut client, mut told) = (Client::new(&host, session), Told::new());
        ends(&mut host, died, 1);
        ends(&mut host, done, 0);
        ends(&mut host, busy, 0);
        let why = phux_core::block::Withdrawn::NotShared;
        assert!(host.report(Op::Withdraw { block: back, why }));
        host.does(Request::close(CloseTarget::Block(closed), 0));
        host.does(Request::place(moved, new_tab(elsewhere)));
        ends(&mut host, exited, 0);
        ends(&mut host, crashed, 139);
        if gap {
            let _ = client.mirror.missed();
            client.read(&host);
        } else {
            client.listen(&host);
        }
        let ended = |code| {
            Open::Known(LeftWhy::Ended {
                outcome: Outcome::Exited { code }.into(),
            })
        };
        let expected = [
            (died, ended(1)),
            (busy, ended(0)),
            (back, LeftWhy::Withdrawn.into()),
            (crashed, ended(139)),
        ];
        assert_eq!(gone(&news(&mut client, &mut told)), expected, "gap: {gap}");
        assert_eq!(client.view().left().len(), 8);
        // Reading again brings nothing new.
        let _ = client.mirror.missed();
        client.read(&host);
        assert_eq!(news(&mut client, &mut told), []);
    }
}

#[test]
fn a_reason_of_a_newer_server_is_told() {
    let (host, session, shell) = Host::with_shell();
    let mut read = host.read(session).unwrap();
    let mut mirror = Mirror::new();
    let _ = mirror.read(read.clone());
    let made_by = read.blocks[0].block.made_by.known.clone();
    let mut left = |why: serde_json::Value| {
        let text = json!({"block": shell, "name": null, "made_by": made_by,
            "converses": false, "at": 5, "why": why});
        read.left = vec![serde_json::from_value(text).unwrap()];
        let _ = mirror.missed();
        assert_eq!(mirror.read(read.clone()), Heard::Changed);
        mirror.news(&mut Told::new()).len()
    };
    assert_eq!(left(json!("evaporated")), 1);
    assert_eq!(left(json!("replaced")), 0);
    assert_eq!(left(json!({"moved": {"to": session}})), 0);
    // It may be a session this client can't see.
    assert_eq!(left(json!({"moved": {"to": null}})), 0);
}

#[test]
fn a_block_someone_stopped_is_gone_without_news() {
    let (mut host, session, _) = Host::with_shell();
    let helper = host.open_block(new_block(crate::host::OUTSIDE), nowhere(session));
    let run = RunId(1);
    assert!(host.report(Op::RunStarted {
        block: helper,
        run,
        generation: CreatorGeneration(3),
        proc: None,
    }));
    let mut client = Client::new(&host, session);
    host.does(Request::stop(helper, run, false));
    ends(&mut host, helper, 130);
    client.listen(&host);
    assert!(client.view().block(helper).is_none());
    assert_eq!(news(&mut client, &mut Told::new()), []);
}

#[test]
fn only_the_last_blocks_that_left_are_kept() {
    let (mut host, session, _) = Host::with_shell();
    let mut client = Client::new(&host, session);
    for _ in 0..40 {
        let block = host.open(SHELL, nowhere(session));
        host.does(Request::close(CloseTarget::Block(block), 0));
    }
    client.listen(&host);
    assert_eq!(client.view().left().len(), MOST_LEFT);
    assert_eq!(
        *client.view(),
        SessionView::new(host.read(session).unwrap())
    );
    // And a change that is refused puts them back.
    let before = client.view().clone();
    let mut view = before.clone();
    let mut last = host.sent[&session].last().unwrap().clone();
    last.at = At::View(before.view() + 1);
    last.changes.push(Change::Unknown);
    assert_eq!(view.apply(last), Step::ReadAgain);
    assert_eq!(view, before);
}

/// A creator that stops sharing a block takes its name back, also after the
/// block left.
#[test]
fn a_name_that_is_taken_back_goes_from_what_left_and_is_no_news() {
    let (mut host, session, _) = Host::with_shell();
    let helper = host.open_block(agent("secret"), nowhere(session));
    let other = host.open_block(agent("other"), nowhere(session));
    let (mut client, mut told) = (Client::new(&host, session), Told::new());
    ends(&mut host, helper, 1);
    ends(&mut host, other, 1);
    client.listen(&host);
    assert_eq!(news(&mut client, &mut told).len(), 2);
    let mut left = client.view().left()[0].clone();
    assert_eq!((left.block, left.name.as_deref()), (helper, Some("secret")));
    left.name = None;
    let mut update = host.sent[&session].last().unwrap().clone();
    update.at = At::View(client.view().view() + 1);
    update.changes = vec![Change::BlockGone(helper), Change::Left(Box::new(left))];
    assert_eq!(client.mirror.update(update), Heard::Changed);
    let names = |client: &Client| -> Vec<_> {
        let left = client.view().left().iter();
        left.map(|left| (left.block, left.name.clone())).collect()
    };
    let expected = [(helper, None), (other, Some("other".to_owned()))];
    assert_eq!(names(&client), expected);
    // Compared with the picture before it alone, too.
    assert_eq!(news(&mut client, &mut Told::new()), []);
    // A block that comes back and leaves again is another entry.
    let mut again = client.view().left()[0].clone();
    again.at = Stamp(again.at.0 + 1000);
    let mut update = host.sent[&session].last().unwrap().clone();
    update.at = At::View(client.view().view() + 1);
    update.changes = vec![Change::Left(Box::new(again))];
    assert_eq!(client.mirror.update(update), Heard::Changed);
    assert_eq!(client.view().left().len(), 3);
    assert_eq!(news(&mut client, &mut Told::new()).len(), 1);
}

/// Two blocks that leave in one commit leave at the same moment, so only the
/// order they were sent in says which is first.
#[test]
fn blocks_that_leave_together_are_listed_as_the_server_lists_them() {
    // Two, and more than are kept, so that the order decides which are.
    for count in [2, MOST_LEFT + 3] {
        let (mut host, session, first) = Host::with_shell();
        for _ in 1..count {
            host.open(SHELL, crate::host::with(first));
        }
        let before = SessionView::new(host.read(session).unwrap());
        let tab = CloseTarget::Tab(host.tab(first));
        host.does(Request::close(tab, 0));
        let sent = host.sent[&session].last().unwrap().clone();
        let fresh = SessionView::new(host.read(session).unwrap());
        assert_eq!(fresh.left().len(), count.min(MOST_LEFT));
        assert!(
            fresh
                .left()
                .iter()
                .all(|left| left.at == fresh.left()[0].at)
        );
        for by in 0..sent.changes.len() {
            let mut update = sent.clone();
            crate::random::mix(&mut update.changes, by);
            let mut view = before.clone();
            assert_eq!(view.apply(update), Step::Done);
            assert_eq!(view, fresh, "turned by {by}");
        }
    }
}
