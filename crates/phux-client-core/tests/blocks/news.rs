//! What a person should hear about, once each.

use phux_client_core::blocks::{
    At, Change, Heard, LeftWhy, MOST_LEFT, Mirror, News, Port as _, Request, SessionView, Step,
    Told, Unseen,
};
use phux_core::Stamp;
use phux_core::block::{
    BlockKey, CloseTarget, CreatorGeneration, NewBlock, Op, Open, Outcome, RunId, RunState, Side,
};
use proptest::prelude::*;
use serde_json::json;

use crate::cards::{ask, says};
use crate::host::{Client, Host, SHELL, agent, at, new_block, new_tab, nowhere};
use crate::random::{deeds, small_host};

fn news(client: &mut Client, told: &mut Told) -> Vec<News> {
    client.mirror.news(told)
}

fn asked(block: BlockKey, id: &str) -> News {
    News::Asked {
        block,
        run: Some(RunId(1)),
        ask: id.to_owned(),
    }
}

fn ends(host: &mut Host, block: BlockKey, code: i32) {
    let run = host.model.block(block).unwrap().run.as_ref().unwrap().id;
    let outcome = Outcome::Exited { code };
    assert!(host.report(Op::RunEnded {
        block,
        run,
        outcome
    }));
}

/// Agents that stay when they end.
fn kept(id: &str) -> NewBlock {
    NewBlock {
        on_end: phux_core::block::OnEnd::Keep,
        ..agent(id)
    }
}

#[test]
fn a_question_is_heard_once_whatever_happens_on_the_way() {
    let (mut host, session, _) = Host::with_shell();
    let helper = host.open_block(agent("helper"), nowhere(session));
    host.now(helper, |live| live.asks.push(ask("old")));
    let (mut client, mut told) = (Client::new(&host, session), Told::new());
    // It was there before anyone looked, and is in the list of questions.
    assert_eq!(news(&mut client, &mut told), []);
    host.now(helper, |live| live.asks.push(ask("new")));
    client.listen(&host);
    assert_eq!(news(&mut client, &mut told), [asked(helper, "new")]);
    host.now(helper, |live| live.asks[1].revision += 1);
    client.listen(&host);
    assert_eq!(news(&mut client, &mut told), []);
    // Found only by reading again.
    host.now(helper, |live| live.asks.push(ask("missed")));
    let _ = client.mirror.missed();
    client.read(&host);
    client.heard = host.sent[&session].len();
    assert_eq!(news(&mut client, &mut told), [asked(helper, "missed")]);
    // A server that restarted hears them all again from their creator.
    let asks = host.live[&helper].asks.clone();
    host.restart();
    let _ = client.mirror.missed();
    client.read(&host);
    client.heard = 0;
    host.now(helper, |live| live.asks = asks);
    client.listen(&host);
    assert_eq!(news(&mut client, &mut told), []);
    // The next session it goes to has it too.
    let elsewhere = host.session("elsewhere");
    let mut second = Client::new(&host, elsewhere);
    host.does(Request::place(helper, new_tab(elsewhere)));
    second.listen(&host);
    client.listen(&host);
    assert_eq!(second.view().live_of(helper).unwrap().asks.len(), 3);
    assert_eq!(news(&mut second, &mut told), []);
    assert_eq!(news(&mut client, &mut told), []);
}

#[test]
fn every_finish_is_heard_once_also_through_a_gap() {
    let (mut host, session, _) = Host::with_shell();
    let helper = host.open_block(agent("helper"), nowhere(session));
    let (mut client, mut told) = (Client::new(&host, session), Told::new());
    let finished = |at| News::Finished {
        block: helper,
        at: Stamp(at),
    };
    for (at, gap) in [(10, false), (20, true), (30, false)] {
        host.now(helper, |live| {
            live.finished = Some(Stamp(at));
            live.unseen = Some(Unseen {
                what: phux_client_core::blocks::Happened::Finished.into(),
                since: Stamp(at),
            });
        });
        if gap {
            let _ = client.mirror.missed();
            client.read(&host);
            client.heard = host.sent[&session].len();
        } else {
            client.listen(&host);
        }
        assert_eq!(news(&mut client, &mut told), [finished(at)]);
        assert_eq!(news(&mut client, &mut told), []);
    }
    let unseen = |client: &Client| {
        let rows = phux_client_core::blocks::rows(client.view());
        rows.iter().any(|row| row.finished_unseen)
    };
    assert!(unseen(&client));
    // Looking clears it, but not what happened after that look.
    // In a tab it is marked as well.
    let mut placed = host.read(session).unwrap();
    let mark = host.live[&helper].clone();
    placed.blocks[0].live = mark.clone();
    placed.blocks[1].live = mark;
    let placed = SessionView::new(placed);
    let rows = phux_client_core::blocks::rows(&placed);
    assert!(rows.iter().all(|row| row.finished_unseen));
    host.seen(&[(helper, Stamp(20))]).unwrap();
    client.listen(&host);
    assert!(unseen(&client));
    host.seen(&[(helper, Stamp(30))]).unwrap();
    client.listen(&host);
    assert!(!unseen(&client));
    assert_eq!(news(&mut client, &mut told), []);
}

#[test]
fn an_agent_that_fails_or_is_lost_is_news_and_a_shell_is_not() {
    let (mut host, session, shell) = Host::with_shell();
    let [bad, good, lost] = ["bad", "good", "lost"].map(|id| {
        let block = kept(id);
        host.open_block(block, nowhere(session))
    });
    let keep = NewBlock {
        on_end: phux_core::block::OnEnd::Keep,
        ..new_block(SHELL)
    };
    let kept_shell = host.open_block(keep, at(shell, Side::Right));
    let (mut client, mut told) = (Client::new(&host, session), Told::new());
    ends(&mut host, bad, 2);
    ends(&mut host, good, 0);
    ends(&mut host, kept_shell, 2);
    let run = RunId(1);
    assert!(host.report(Op::RunLost { block: lost, run }));
    client.listen(&host);
    let failed = News::Failed {
        block: bad,
        run,
        outcome: Some(Outcome::Exited { code: 2 }),
    };
    let expected = [failed, News::Lost { block: lost, run }];
    assert_eq!(news(&mut client, &mut told), expected);
    // The same from a read alone.
    let (mut mirror, mut told) = (Mirror::new(), Told::new());
    let mut read = host.read(session).unwrap();
    for row in &mut read.blocks {
        let run = row.block.run.as_mut().unwrap();
        (run.state, run.ended, run.outcome) = (RunState::Running, None, None);
    }
    let _ = mirror.read(read);
    assert_eq!(mirror.news(&mut told), []);
    let _ = mirror.missed();
    let _ = mirror.read(host.read(session).unwrap());
    let mut heard = mirror.news(&mut told);
    heard.sort_by_key(|news| !matches!(news, News::Failed { .. }));
    assert_eq!(heard, expected);
    let _: Option<&SessionView> = mirror.view();
}

#[test]
fn what_someone_stopped_did_not_fail() {
    let (mut host, session, _) = Host::with_shell();
    let keep = NewBlock {
        on_end: phux_core::block::OnEnd::Keep,
        ..new_block(crate::host::OUTSIDE)
    };
    let helper = host.open_block(keep, nowhere(session));
    let run = RunId(1);
    assert!(host.report(Op::RunStarted {
        block: helper,
        run,
        generation: CreatorGeneration(3),
        proc: None,
    }));
    let (mut client, mut told) = (Client::new(&host, session), Told::new());
    host.does(Request::stop(helper, run, false));
    ends(&mut host, helper, 130);
    client.listen(&host);
    assert_eq!(news(&mut client, &mut told), []);
}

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
fn a_close_that_was_given_up_is_news() {
    let (mut host, session, shell) = Host::with_shell();
    let other = host.open(SHELL, new_tab(session));
    let mut told = Told::new();
    for gap in [false, true] {
        let mut client = Client::new(&host, session);
        let target = CloseTarget::Tab(host.tab(shell));
        let close = host
            .does(Request::close(target, 5000))
            .closing
            .unwrap()
            .close;
        client.listen(&host);
        assert_eq!(news(&mut client, &mut told), []);
        host.does(Request::undo_close(None));
        if gap {
            let _ = client.mirror.missed();
            client.read(&host);
        } else {
            client.listen(&host);
        }
        assert_eq!(news(&mut client, &mut told), [News::Kept { close, target }]);
    }
    // One that landed is what someone asked for.
    let mut client = Client::new(&host, session);
    let target = CloseTarget::Block(other);
    let close = host
        .does(Request::close(target, 5000))
        .closing
        .unwrap()
        .close;
    host.now += 10_000;
    assert!(host.report(Op::CloseExpired { close }));
    client.listen(&host);
    assert_eq!(news(&mut client, &mut told), []);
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
}

/// Each change brings only what is new in it, and a read what is new since
/// the picture before it, without remembering anything else.
#[test]
fn a_change_does_not_repeat_what_was_there_before_it() {
    let (mut host, session, shell) = Host::with_shell();
    let bad = host.open_block(kept("bad"), nowhere(session));
    let crash = host.open(SHELL, at(shell, Side::Right));
    let mut client = Client::new(&host, session);
    host.now(bad, |live| live.asks.push(ask("q")));
    ends(&mut host, bad, 2);
    ends(&mut host, crash, 2);
    client.listen(&host);
    let fresh = |client: &mut Client| news(client, &mut Told::new());
    assert_eq!(fresh(&mut client).len(), 3);
    host.now(bad, |live| live.status = Some(says("x")));
    host.does(Request::rename_block(bad, Some("y".to_owned())));
    host.does(Request::close(CloseTarget::Block(shell), 5000));
    client.listen(&host);
    assert_eq!(fresh(&mut client), []);
    let _ = client.mirror.missed();
    client.read(&host);
    assert_eq!(fresh(&mut client), []);
}

#[test]
fn what_came_and_went_while_a_read_was_on_its_way_is_no_news() {
    let (mut host, session, _) = Host::with_shell();
    let helper = host.open_block(agent("helper"), nowhere(session));
    let mut client = Client::new(&host, session);
    let _ = client.mirror.missed();
    let read = host.read(session).unwrap();
    let before = host.sent[&session].len();
    host.now(helper, |live| live.asks.push(ask("over")));
    host.now(helper, |live| live.asks.clear());
    host.now(helper, |live| live.asks.push(ask("open")));
    for update in host.sent[&session][before..].iter().cloned() {
        assert_eq!(client.mirror.update(update), Heard::Same);
    }
    assert_eq!(client.mirror.read(read), Heard::Changed);
    let heard = news(&mut client, &mut Told::new());
    assert_eq!(heard, [asked(helper, "open")]);
}

#[test]
fn a_second_run_that_fails_is_told_too() {
    let (mut host, session, _) = Host::with_shell();
    let bad = host.open_block(kept("bad"), nowhere(session));
    ends(&mut host, bad, 2);
    let mut client = Client::new(&host, session);
    let _ = news(&mut client, &mut Told::new());
    let mut again = host.read(session).unwrap();
    let row = again.blocks.iter_mut().find(|row| row.block.key == bad);
    row.unwrap().block.run.as_mut().unwrap().id = RunId(2);
    let _ = client.mirror.missed();
    let _ = client.mirror.read(again);
    let heard = news(&mut client, &mut Told::new());
    assert!(
        matches!(heard[..], [News::Failed { run: RunId(2), .. }]),
        "{heard:?}"
    );
}

#[test]
fn a_change_told_in_steps_is_compared_with_what_was_before_all_of_it() {
    let (mut host, session, _) = Host::with_shell();
    let bad = host.open_block(kept("bad"), nowhere(session));
    let mut client = Client::new(&host, session);
    ends(&mut host, bad, 2);
    let mut update = host.sent[&session].last().unwrap().clone();
    let mut named = host.model.block(bad).unwrap().clone();
    named.name = Some("again".to_owned());
    update.changes.push(Change::Block(Box::new(named)));
    assert_eq!(client.mirror.update(update), Heard::Changed);
    assert_eq!(news(&mut client, &mut Told::new()).len(), 1);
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

proptest! {
    /// Whether every update arrives or only a read now and then, a client
    /// hears nothing twice and misses no question that still waits.
    #[test]
    fn nothing_is_heard_twice_and_no_open_question_is_missed(
        deeds in deeds(60),
        gaps in prop::collection::vec(0..4_u8, 60),
    ) {
        let (mut host, sessions) = small_host();
        let mut clients = sessions.map(|session| Client::new(&host, session));
        let (mut told, mut heard) = (Told::new(), Vec::new());
        for (deed, gap) in deeds.iter().zip(&gaps) {
            let _ = deed.done(&mut host);
            for client in &mut clients {
                if host.model.session(client.session).is_none() {
                    continue;
                }
                if *gap == 0 {
                    let _ = client.mirror.missed();
                    client.read(&host);
                    client.heard = host.sent.get(&client.session).map_or(0, Vec::len);
                } else if *gap == 1 {
                    client.listen(&host);
                }
                heard.extend(client.mirror.news(&mut told));
            }
        }
        for client in &mut clients {
            if host.model.session(client.session).is_some() {
                client.listen(&host);
                heard.extend(client.mirror.news(&mut told));
            }
        }
        for (n, one) in heard.iter().enumerate() {
            prop_assert!(!heard[n + 1..].contains(one), "twice: {:?}", one);
        }
        for client in &clients {
            if host.model.session(client.session).is_none() {
                continue;
            }
            for question in phux_client_core::blocks::questions(client.view()) {
                let known = heard.iter().any(|news| {
                    matches!(news, News::Asked { block, ask, .. }
                        if *block == question.block && *ask == question.ask.id)
                });
                prop_assert!(known, "never heard: {:?}", question);
            }
        }
    }
}
