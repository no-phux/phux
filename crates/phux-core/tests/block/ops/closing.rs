//! Closing: planned whole, undoable, landed whole.

use phux_core::block::{
    CloseTarget, CreatorGeneration, Delta, Effect, Event, External, Gone, NewBlock, Op, Outcome,
    Place, PlaceAt, Record, Refusal, Side, StartNow, Why,
};
use phux_core::{SessionLifetime, Verb};

use super::host::{
    Host, LOCAL, OUTSIDE, announced, beside, close, creator, detached, from_block, new_block,
    new_tab, open, stopped,
};
use crate::support::{FAR, INTAKE};

const UNDO: u32 = 5000;

#[test]
fn a_reopened_tab_is_exactly_as_it_was() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let c = host.block(PlaceAt::Stack { with: b });
    let tab = host.tab(a);
    let share = phux_core::block::Share::new(2718).unwrap();
    host.ok(Op::SetDivider {
        between: (a, b),
        share,
    });
    host.ok(Op::SetFront { block: c });
    host.ok(Op::TabRename {
        tab,
        name: Some("build".to_owned()),
    });
    let before = host.model.clone();

    let closed = host.ok(close(CloseTarget::Tab(tab), UNDO));
    let closing = closed.reply.closing.unwrap();
    assert_eq!(closing.until.0, host.now + u64::from(UNDO));
    assert!(
        closed.effects.is_empty(),
        "nothing stops while it can be undone"
    );
    assert!([a, b, c].iter().all(|key| host.model.is_closing(*key)));
    // Work elsewhere goes on.
    let other = host.block(new_tab(session));

    host.ok(Op::UndoClose {
        close: Some(closing.close),
    });
    assert_eq!(host.model.tab(tab), before.tab(tab), "its revision too");
    for key in [a, b, c] {
        assert_eq!(host.model.block(key), before.block(key));
        assert!(!host.model.is_closing(key));
    }
    assert_eq!(
        host.model.session(session).unwrap().tabs,
        [tab, host.tab(other)]
    );
}

#[test]
fn a_close_is_all_or_nothing() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let bound = host.open(
        NewBlock {
            bound_to: Some(b),
            ..new_block(LOCAL)
        },
        detached(session),
    );
    let tab = host.tab(a);
    let before = host.model.clone();
    let targets = [CloseTarget::Tab(tab), CloseTarget::Session(session)];

    // One block of the plan is out of reach, though only bound to another.
    host.forbidden = vec![(Verb::Terminate, Record::Block(bound))];
    for target in targets.into_iter().chain([CloseTarget::Block(b)]) {
        for undo in [0, UNDO] {
            let refused = host.refused(close(target, undo));
            let on = Record::Block(bound);
            assert_eq!(
                refused,
                Refusal::Unauthorized {
                    verb: Verb::Terminate,
                    on,
                    bound_to: Some(b)
                }
            );
        }
    }
    host.forbidden.clear();
    // One of them runs, and the caller asked for none to.
    for target in targets {
        let only_if_empty = Op::Close {
            target,
            undo_for_ms: 0,
            only_if_empty: true,
            force: false,
        };
        assert!(matches!(
            host.refused(only_if_empty),
            Refusal::StillRunning(_)
        ));
    }
    assert_eq!(host.model, before);

    let closed = host.ok(close(CloseTarget::Tab(tab), 0));
    assert_eq!(stopped(&closed), [a, b, bound]);
    assert_eq!(host.model.blocks().count(), 0);
}

#[test]
fn a_locked_tab_keeps_its_last_block() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let tab = host.tab(a);
    host.ok(Op::TabLock { tab, locked: true });
    let locked = Refusal::TabLocked(tab);
    assert_eq!(host.refused(close(CloseTarget::Tab(tab), UNDO)), locked);
    assert_eq!(host.refused(close(CloseTarget::Tab(tab), 0)), locked);

    // Closing and stopping blocks count as gone.
    let pending = host
        .ok(close(CloseTarget::Block(a), UNDO))
        .reply
        .closing
        .unwrap();
    assert_eq!(host.refused(close(CloseTarget::Block(b), UNDO)), locked);
    assert_eq!(
        host.refused(Op::Place {
            block: b,
            at: new_tab(session)
        }),
        locked
    );
    assert_eq!(
        host.refused(Op::Place {
            block: b,
            at: detached(session)
        }),
        locked
    );
    host.ok(Op::UndoClose {
        close: Some(pending.close),
    });
    let run = host.run(a);
    host.ok(Op::StopRun {
        block: a,
        run,
        force: false,
    });
    assert_eq!(host.refused(close(CloseTarget::Block(b), 0)), locked);
    let run = host.run(b);
    assert_eq!(
        host.refused(Op::StopRun {
            block: b,
            run,
            force: false
        }),
        locked
    );

    // A remote block is a block.
    let far = host.remote(false, beside(b, Side::Below));
    host.ok(close(CloseTarget::Block(b), 0));
    assert_eq!(host.refused(close(CloseTarget::Block(far), 0)), locked);

    // A program that ends by itself is not a close, nor does a lock hold a
    // whole session.
    host.ended(far, Outcome::Exited { code: 0 });
    host.ended(a, Outcome::Exited { code: 0 });
    assert!(host.model.tab(tab).is_none());
    let c = host.block(new_tab(session));
    let tab = host.tab(c);
    host.ok(Op::TabLock { tab, locked: true });
    host.ok(close(CloseTarget::Session(session), 0));
    assert!(host.model.tab(tab).is_none());
}

#[test]
fn closing_blocks_never_ends_a_persistent_session() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let tab = host.tab(a);
    let pending = host
        .ok(close(CloseTarget::Block(a), UNDO))
        .reply
        .closing
        .unwrap();
    host.expire(pending.close);
    host.ended(b, Outcome::Signaled { signal: 9 });
    assert!(host.model.tab(tab).is_none());
    assert!(host.model.session(session).unwrap().tabs.is_empty());

    let short = host.session("short", SessionLifetime::Persistent, Vec::new());
    let last = host.block(detached(short));
    host.ok(Op::SessionSetLifetime {
        session: short,
        lifetime: SessionLifetime::Ephemeral,
    });
    assert!(
        host.model.session(short).is_some(),
        "a detached block keeps it"
    );
    host.ok(close(CloseTarget::Block(last), 0));
    assert!(host.model.session(short).is_none());
    assert_eq!(
        host.refused(close(CloseTarget::Session(INTAKE), UNDO)),
        Refusal::Intake
    );
}

#[test]
fn closing_a_lead_never_closes_what_it_started() {
    let mut host = Host::new();
    let session = host.work();
    let lead = host.block(new_tab(session));
    let caller = from_block(lead);
    let helper = host
        .try_as(&caller, open(new_block(LOCAL), beside(lead, Side::Right)))
        .unwrap();
    let helper = helper.reply.blocks[0].block;
    let shown = NewBlock {
        runs_in: Some(crate::support::here(0)),
        ..new_block(LOCAL)
    };
    let why = Why::ShownWith { block: lead };
    let shown = host.open(shown, PlaceAt::Detached { session, why });
    let bound = NewBlock {
        bound_to: Some(lead),
        ..new_block(LOCAL)
    };
    let bound = host.open(bound, detached(session));

    let pending = host
        .ok(close(CloseTarget::Block(lead), UNDO))
        .reply
        .closing
        .unwrap();
    let landed = host.expire(pending.close);
    assert_eq!(stopped(&landed), [lead, bound]);
    assert!(
        landed
            .transition
            .events
            .contains(&Event::Left(bound, Gone::Closed))
    );
    let record = host.model.block(helper).unwrap();
    assert_eq!(
        record.started_by.party,
        caller.attribution().party,
        "still says who"
    );
    // What was only drawn in it is not lost with it.
    let place = host.model.place(shown).unwrap();
    assert!(matches!(place, Place::Detached(d) if d.why == Why::NotPlaced.into()));
}

#[test]
fn placing_a_closing_block_undoes_its_close() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let bound = NewBlock {
        bound_to: Some(a),
        ..new_block(LOCAL)
    };
    let bound = host.open(bound, detached(session));
    host.ok(close(CloseTarget::Block(a), UNDO));
    assert!(host.model.is_closing(bound));
    let placed = host.ok(Op::Place {
        block: bound,
        at: beside(b, Side::Below),
    });
    assert!(
        !host.model.is_closing(a),
        "one can't stay without the other"
    );
    assert!(
        placed
            .transition
            .events
            .iter()
            .any(|e| matches!(e, Event::CloseUndone(_)))
    );

    // Out of a closing tab is out of the close; within it is not.
    let tab = host.tab(a);
    let pending = host
        .ok(close(CloseTarget::Tab(tab), UNDO))
        .reply
        .closing
        .unwrap();
    let within = Op::Place {
        block: b,
        at: beside(a, Side::Left),
    };
    assert_eq!(host.refused(within), Refusal::Closing(pending.close));
    host.ok(Op::Place {
        block: b,
        at: new_tab(session),
    });
    assert!(!host.model.is_closing(b));
    // Its other half stays behind in the tab.
    let half = Op::Place {
        block: bound,
        at: new_tab(session),
    };
    assert_eq!(host.refused(half), Refusal::Closing(pending.close));
    assert_eq!(stopped(&host.expire(pending.close)), [a, bound]);
    assert!(host.model.block(b).is_some());
}

#[test]
fn nothing_new_joins_what_is_closing() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let other = host.session("other", SessionLifetime::Persistent, Vec::new());
    let guest = host.block(new_tab(other));
    let (tab, guest_tab) = (host.tab(a), host.tab(guest));
    let joins = |target| {
        let bound = NewBlock {
            bound_to: Some(a),
            ..new_block(LOCAL)
        };
        let mut all = vec![
            open(new_block(LOCAL), beside(a, Side::Left)),
            open(
                new_block(LOCAL),
                PlaceAt::Edge {
                    tab,
                    side: Side::Left,
                    share: None,
                },
            ),
            open(bound, detached(other)),
            Op::Place {
                block: guest,
                at: PlaceAt::Stack { with: a },
            },
            Op::TabLock { tab, locked: true },
        ];
        if target == CloseTarget::Session(session) {
            all.extend([
                open(new_block(LOCAL), new_tab(session)),
                open(new_block(LOCAL), detached(session)),
                Op::Place {
                    block: guest,
                    at: detached(session),
                },
                Op::TabMove {
                    tab: guest_tab,
                    to: session,
                    index: 0,
                },
                Op::SessionEnsure {
                    name: "work".to_owned(),
                    lifetime: SessionLifetime::Persistent,
                    attrs: phux_core::Attrs::default(),
                    tabs: Vec::new(),
                },
            ]);
        }
        all
    };
    for target in [CloseTarget::Tab(tab), CloseTarget::Session(session)] {
        let all = joins(target);
        let pending = host_close(&mut host, target);
        for op in all {
            assert_eq!(host.refused(op), Refusal::Closing(pending));
        }
        host.ok(Op::UndoClose {
            close: Some(pending),
        });
    }
}

fn host_close(host: &mut Host, target: CloseTarget) -> phux_core::OperationId {
    host.ok(close(target, UNDO)).reply.closing.unwrap().close
}

#[test]
fn a_borrowed_block_is_only_taken_off_screen() {
    let mut host = Host::new();
    let session = host.work();
    let mine = host.remote(false, new_tab(session));
    let theirs = host.remote(true, beside(mine, Side::Right));
    assert!(
        host.model.block(theirs).unwrap().run.is_none(),
        "nothing starts"
    );
    let tab = host.tab(mine);
    let pending = host_close(&mut host, CloseTarget::Tab(tab));
    assert_eq!(host.model.owed().count(), 0, "undo works offline");
    let landed = host.expire(pending);
    assert_eq!(
        landed.effects,
        [Effect::Tell {
            host: FAR,
            block: mine,
            close: pending,
            force: false,
        }]
    );
    assert!(
        landed
            .transition
            .events
            .contains(&Event::Left(theirs, Gone::Unshown))
    );
    let owed: Vec<_> = host
        .model
        .owed()
        .map(|owed| (owed.host, owed.block))
        .collect();
    assert_eq!(owed, [(FAR, mine)]);

    // It can't come back while its host still has to hear.
    let again = NewBlock {
        key: Some(mine),
        borrow: true,
        ..new_block(LOCAL)
    };
    let again = Op::Open {
        block: Box::new(again),
        at: new_tab(session),
        on: Some(FAR),
    };
    assert_eq!(host.refused(again.clone()), Refusal::CloseOwed(mine));
    let settled = Op::OwedSettled {
        host: FAR,
        block: mine,
        close: pending,
    };
    assert_eq!(host.refused(settled.clone()), Refusal::NotTheOwner);
    host.report(settled);
    host.ok(again);

    // Named, even a borrowed one ends.
    let theirs = host.remote(true, new_tab(session));
    host.ok(close(CloseTarget::Block(theirs), 0));
    assert_eq!(host.model.owed().count(), 1);
}

#[test]
fn a_close_remembers_how_and_when_it_was_asked() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(new_tab(session));
    let first = host
        .ok(close(CloseTarget::Block(a), 60_000))
        .reply
        .closing
        .unwrap();
    let second = host
        .ok(close(CloseTarget::Block(b), 1))
        .reply
        .closing
        .unwrap();
    // The newest is the last asked for, though it lands first.
    host.ok(Op::UndoClose { close: None });
    assert!(!host.model.is_closing(b) && host.model.is_closing(a));
    let gone = Op::UndoClose {
        close: Some(second.close),
    };
    assert_eq!(
        host.refused(gone),
        Refusal::NotFound(Record::Close(second.close))
    );

    // The newest the caller may undo.
    host.ok(close(CloseTarget::Block(b), UNDO));
    host.forbidden = vec![(Verb::Terminate, Record::Block(b))];
    host.ok(Op::UndoClose { close: None });
    assert!(host.model.is_closing(b) && !host.model.is_closing(a));
    assert_eq!(
        host.refused(Op::UndoClose { close: None }),
        Refusal::NothingToUndo
    );
    host.forbidden.clear();

    // Asking again is the same close; asking harder counts.
    let again = host
        .ok(close(CloseTarget::Block(a), UNDO))
        .reply
        .closing
        .unwrap();
    assert_ne!(again.close, first.close);
    let harder = Op::Close {
        target: CloseTarget::Block(a),
        undo_for_ms: 60_000,
        only_if_empty: false,
        force: true,
    };
    assert_eq!(host.ok(harder).reply.closing, Some(again));
    let early = Op::CloseExpired { close: again.close };
    let refused = host.try_as(&phux_core::block::Caller::server(), early.clone());
    assert_eq!(refused.unwrap_err(), Refusal::TooEarly(again.until));
    assert_eq!(host.refused(early), Refusal::NotTheOwner);
    let landed = host.expire(again.close);
    assert!(matches!(
        landed.effects[..],
        [Effect::Stop { force: true, .. }]
    ));
}

fn external<'a>(host: &'a Host, id: &str) -> &'a External {
    let creator = OUTSIDE.parse().unwrap();
    host.model.external(&creator, &id.parse().unwrap()).unwrap()
}

#[test]
fn what_someone_closed_stays_closed_until_someone_opens_it() {
    let mut host = Host::new();
    let session = host.work();
    let talk = host.announce(announced("talk"), new_tab(session));
    let pending = host_close(&mut host, CloseTarget::Block(talk));
    assert_eq!(
        external(&host, "talk").closed,
        None,
        "it can still be undone"
    );
    host.expire(pending);
    let at = external(&host, "talk").closed.unwrap();
    let outside = creator(OUTSIDE, 3);
    let back = open(announced("talk"), detached(INTAKE));
    let refused = host.try_as(&outside, back.clone()).unwrap_err();
    assert_eq!(refused, Refusal::ClosedHere { block: talk, at });

    let asked = NewBlock {
        start: StartNow::Yes,
        ..announced("talk")
    };
    let again = host.open(asked, new_tab(session));
    assert_eq!(again, talk, "the same key");
    assert_eq!(external(&host, "talk").closed, None);
    assert_eq!(host.run(talk).get(), 2, "and never the same run");
    host.try_as(&outside, back).unwrap();
}

#[test]
fn closing_where_it_ran_does_not_stop_it_resuming_elsewhere() {
    let mut host = Host::new();
    let session = host.work();
    let first = host.block(new_tab(session));
    let bound = NewBlock {
        bound_to: Some(first),
        ..announced("talk")
    };
    let why = Why::ShownWith { block: first };
    let talk = host.announce(bound.clone(), PlaceAt::Detached { session, why });
    let tab = host.tab(first);
    host.ok(close(CloseTarget::Tab(tab), 0));
    assert_eq!(external(&host, "talk").closed, None);
    let last_run = external(&host, "talk").last_run.unwrap();
    let second = host.block(new_tab(session));
    let bound = NewBlock {
        bound_to: Some(second),
        ..bound
    };
    assert_eq!(host.announce(bound, detached(session)), talk);
    assert_eq!(host.run(talk), last_run.next());
    // The old life's end settles its own stop and does not reach the new one.
    let late = Op::RunEnded {
        block: talk,
        run: last_run,
        outcome: Outcome::Finished { ok: true },
        why: None,
    };
    host.try_as(&creator(OUTSIDE, 3), late.clone()).unwrap();
    assert_eq!(host.run(talk), last_run.next());
    let current = Some(last_run.next());
    let refused = host.try_as(&creator(OUTSIDE, 3), late).unwrap_err();
    assert_eq!(refused, Refusal::Stale { current });
}

#[test]
fn a_block_that_ends_while_closing_takes_the_close_with_it() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let pending = host_close(&mut host, CloseTarget::Block(a));
    let ended = host.ended(a, Outcome::Exited { code: 0 });
    assert!(ended.transition.deltas.contains(&Delta::DropClose(pending)));
    assert!(
        ended
            .transition
            .events
            .contains(&Event::CloseLanded(pending))
    );
    let late = Op::CloseExpired { close: pending };
    assert!(
        host.try_as(&phux_core::block::Caller::server(), late)
            .is_err()
    );
}

#[test]
fn a_lost_block_can_be_closed() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let run = host.run(a);
    host.report(Op::RunLost { block: a, run });
    let landed = host.ok(close(CloseTarget::Block(a), 0));
    let [Effect::Stop { generation, .. }] = &landed.effects[..] else {
        panic!("{:?}", landed.effects);
    };
    assert_eq!(*generation, CreatorGeneration(3));
    assert_eq!(host.model.blocks().count(), 0);
}
