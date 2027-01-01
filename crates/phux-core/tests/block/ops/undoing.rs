//! Undoing what only organized things.

use std::collections::BTreeSet;

use phux_core::block::{
    BlockKey, CloseTarget, NewBlock, Notices, Op, Outcome, PlaceAt, Record, Refusal, Share, Side,
    TagName, Why,
};
use phux_core::{OperationId, SessionLifetime};

use super::host::{Host, LOCAL, beside, close, detached, new_block, new_tab};
use crate::support::INTAKE;

/// The records with their revisions and views left out.
fn shape(host: &Host) -> impl PartialEq + std::fmt::Debug + use<> {
    let mut rows = host.model.clone().into_rows();
    for session in &mut rows.sessions {
        session.view = 0;
        session.revision = phux_core::Revision::FIRST;
    }
    for tab in &mut rows.tabs {
        tab.revision = phux_core::Revision::FIRST;
    }
    for block in &mut rows.blocks {
        block.revision = phux_core::Revision::FIRST;
    }
    (rows.sessions, rows.tabs, rows.blocks)
}

fn send(host: &mut Host, op: Op) -> OperationId {
    host.ok(op).operation
}

#[test]
fn undo_puts_everything_back_and_undoing_that_redoes_it() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let c = host.block(PlaceAt::Stack { with: b });
    let lone = host.block(new_tab(session));
    let bound = NewBlock {
        bound_to: Some(lone),
        ..new_block(LOCAL)
    };
    host.open(bound, detached(session));
    let short = host.session("short", SessionLifetime::Persistent, Vec::new());
    let last = host.block(new_tab(short));
    host.ok(Op::SessionSetLifetime {
        session: short,
        lifetime: SessionLifetime::Ephemeral,
    });
    let (tab, last_tab) = (host.tab(a), host.tab(last));
    let share = Share::new(1234).unwrap();
    let why = Why::Hidden;
    for op in [
        Op::Place {
            block: lone,
            at: beside(b, Side::Above),
        },
        Op::Place {
            block: a,
            at: new_tab(session),
        },
        Op::Place {
            block: c,
            at: PlaceAt::Detached { session, why },
        },
        // Ends a tab and an ephemeral session on the way.
        Op::Place {
            block: last,
            at: PlaceAt::Edge {
                tab,
                side: Side::Left,
                share: None,
            },
        },
        Op::TabMove {
            tab: last_tab,
            to: session,
            index: 0,
        },
        Op::Swap { a, b: lone },
        Op::SetDivider {
            between: (a, b),
            share,
        },
        Op::SetFront { block: c },
        Op::TabRename {
            tab,
            name: Some("x".to_owned()),
        },
        Op::TabLock { tab, locked: true },
        Op::BlockRename {
            block: a,
            name: Some("x".to_owned()),
            apart: None,
        },
        Op::BlockTag {
            block: a,
            add: "build".parse::<TagName>().into_iter().collect(),
            remove: BTreeSet::new(),
        },
        Op::BlockNotices {
            block: a,
            notices: Notices::Off,
        },
        Op::SessionRename {
            session,
            name: "x".to_owned(),
        },
        Op::SessionSetProject {
            session,
            project: Some("x".to_owned()),
        },
        Op::SessionMove {
            session,
            before: Some(INTAKE),
        },
    ] {
        let before = shape(&host);
        let done = send(&mut host, op.clone());
        let after = shape(&host);
        assert_ne!(before, after, "{op:?}");
        let undone = send(&mut host, Op::Undo { original: done });
        assert_eq!(shape(&host), before, "{op:?}");
        assert!(matches!(
            host.refused(Op::Undo { original: done }),
            Refusal::ChangedSince(_)
        ));
        let redone = send(&mut host, Op::Undo { original: undone });
        assert_eq!(shape(&host), after, "{op:?}");
        send(&mut host, Op::Undo { original: redone });
        assert_eq!(shape(&host), before, "{op:?}");
    }
}

fn moved(host: &mut Host) -> (BlockKey, BlockKey, BlockKey, OperationId) {
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let c = host.block(new_tab(session));
    let op = send(
        host,
        Op::Place {
            block: b,
            at: beside(c, Side::Right),
        },
    );
    (a, b, c, op)
}

#[test]
fn undo_is_refused_when_what_it_touched_changed() {
    let mut host = Host::new();
    let (_, b, c, original) = moved(&mut host);
    // Something else happens to the moved block: that is no reason.
    host.ended(c, Outcome::Unobserved);
    let run = host.run(b);
    host.ok(Op::StopRun {
        block: b,
        run,
        force: false,
    });
    let tab = host.tab(b);
    let edit = send(
        &mut host,
        Op::SetDivider {
            between: (b, c),
            share: Share::new(10).unwrap(),
        },
    );
    let changed = Refusal::ChangedSince(Record::Tab(tab));
    assert_eq!(host.refused(Op::Undo { original }), changed);
    // Back as it was, it is as the request left it.
    host.ok(Op::Undo { original: edit });
    host.ok(Op::Undo { original });
}

#[test]
fn undo_joins_nothing_that_is_closing_or_locked() {
    let mut host = Host::new();
    let (a, b, c, original) = moved(&mut host);
    let (here, there) = (host.tab(a), host.tab(c));
    let pending = host
        .ok(close(CloseTarget::Tab(here), 5000))
        .reply
        .closing
        .unwrap();
    assert_eq!(
        host.refused(Op::Undo { original }),
        Refusal::Closing(pending.close)
    );
    host.ok(Op::UndoClose {
        close: Some(pending.close),
    });
    host.ok(Op::Undo { original });

    // Someone locked the tab the move made, so it is not undone from under
    // them.
    let session = host.model.block(b).unwrap().session;
    let out = send(
        &mut host,
        Op::Place {
            block: b,
            at: new_tab(session),
        },
    );
    let tab = host.tab(b);
    let lock = send(&mut host, Op::TabLock { tab, locked: true });
    assert!(host.try_undo(out).is_err());
    host.ok(Op::Undo { original: lock });
    host.ok(Op::Undo { original: out });
    assert_eq!(host.tab(b), here);
    assert_ne!(here, there);
}

impl Host {
    fn try_undo(&mut self, original: OperationId) -> Result<(), Refusal> {
        self.try_as(&super::host::owner(), Op::Undo { original })
            .map(drop)
    }
}

#[test]
fn only_organizing_can_be_undone() {
    let mut host = Host::new();
    let session = host.work();
    let opened = send(
        &mut host,
        super::host::open(new_block(LOCAL), new_tab(session)),
    );
    let block = host.model.blocks().next().unwrap().key;
    let closed = send(&mut host, close(CloseTarget::Block(block), 0));
    for original in [opened, closed, OperationId::from_bytes([0xee; 16])] {
        assert_eq!(host.refused(Op::Undo { original }), Refusal::NothingToUndo);
    }
}

#[test]
fn undo_is_not_stopped_by_what_it_does_not_touch() {
    let mut host = Host::new();
    let session = host.work();
    let first = host.block(new_tab(session));
    let a = host.block(new_tab(session));
    let last = host.block(new_tab(session));
    let (tab, tab_first, tab_last) = (host.tab(a), host.tab(first), host.tab(last));
    // The tab a was alone in goes. Someone opens one, another closes one.
    let moved = send(
        &mut host,
        Op::Place {
            block: a,
            at: beside(last, Side::Left),
        },
    );
    let new = host.block(PlaceAt::NewTab {
        session,
        index: Some(1),
        name: None,
    });
    host.ok(close(CloseTarget::Block(first), 0));
    let redo = send(&mut host, Op::Undo { original: moved });
    assert_eq!(host.tab(a), tab);
    let order = &host.model.session(session).unwrap().tabs;
    assert_eq!(
        *order,
        [host.tab(new), tab, tab_last],
        "back beside its neighbors"
    );
    assert!(!order.contains(&tab_first));
    host.ok(Op::Undo { original: redo });

    // A name comes back after a divider moved.
    let tab = host.tab(last);
    let named = send(
        &mut host,
        Op::TabRename {
            tab,
            name: Some("x".to_owned()),
        },
    );
    host.ok(Op::SetDivider {
        between: (a, last),
        share: Share::new(10).unwrap(),
    });
    host.ok(Op::Undo { original: named });
    assert_eq!(host.model.tab(tab).unwrap().name, None);

    // But not where the order itself was changed.
    let x = send(
        &mut host,
        Op::TabMove {
            tab,
            to: session,
            index: 0,
        },
    );
    host.ok(Op::TabMove {
        tab,
        to: session,
        index: 9,
    });
    let changed = Refusal::ChangedSince(Record::Session(session));
    assert_eq!(host.refused(Op::Undo { original: x }), changed);
}

#[test]
fn undo_puts_no_block_into_a_closing_or_missing_session() {
    let mut host = Host::new();
    let session = host.work();
    let other = host.session("other", SessionLifetime::Persistent, Vec::new());
    let a = host.block(detached(session));
    let original = send(
        &mut host,
        Op::Place {
            block: a,
            at: detached(other),
        },
    );
    host.forbidden = vec![(phux_core::Verb::Organize, Record::Session(session))];
    assert!(matches!(
        host.refused(Op::Undo { original }),
        Refusal::Unauthorized { .. }
    ));
    host.forbidden.clear();
    let pending = send(&mut host, close(CloseTarget::Session(session), 5000));
    assert_eq!(
        host.refused(Op::Undo { original }),
        Refusal::Closing(pending)
    );
    host.expire(pending);
    let gone = Refusal::ChangedSince(Record::Session(session));
    assert_eq!(host.refused(Op::Undo { original }), gone);
}

#[test]
fn an_undo_that_no_longer_fits_says_what_changed() {
    let mut host = Host::new();
    let session = host.work();
    let other = host.session("other", SessionLifetime::Persistent, Vec::new());
    // Something was bound to it where it is now.
    let a = host.block(new_tab(session));
    let original = send(
        &mut host,
        Op::Place {
            block: a,
            at: new_tab(other),
        },
    );
    let child = NewBlock {
        bound_to: Some(a),
        ..new_block(LOCAL)
    };
    let child = host.open(child, detached(other));
    let refused = host.refused(Op::Undo { original });
    assert_eq!(refused, Refusal::ChangedSince(Record::Block(child)));
    // Its creator says there is nothing to show any more.
    let b = host.block(new_tab(session));
    let original = send(
        &mut host,
        Op::Place {
            block: b,
            at: detached(session),
        },
    );
    let facts = phux_core::block::Facts {
        placeable: false,
        ..crate::support::FACTS
    };
    host.report(Op::SetFacts { block: b, facts });
    let refused = host.refused(Op::Undo { original });
    assert_eq!(refused, Refusal::ChangedSince(Record::Block(b)));
    // What it was drawn in is gone.
    let c = host.block(new_tab(session));
    let shown = PlaceAt::Detached {
        session,
        why: Why::ShownWith { block: c },
    };
    let d = host.block(shown);
    let original = send(
        &mut host,
        Op::Place {
            block: d,
            at: detached(session),
        },
    );
    host.ok(close(CloseTarget::Block(c), 0));
    let refused = host.refused(Op::Undo { original });
    assert_eq!(refused, Refusal::ChangedSince(Record::Block(d)));
    // Someone else has the name.
    let original = send(
        &mut host,
        Op::SessionRename {
            session,
            name: "x".to_owned(),
        },
    );
    host.session("work", SessionLifetime::Persistent, Vec::new());
    assert!(matches!(
        host.refused(Op::Undo { original }),
        Refusal::NameTaken(_)
    ));
}

#[test]
fn undo_names_the_session_that_has_the_name_now() {
    let mut host = Host::new();
    let first = host.session("x", SessionLifetime::Persistent, Vec::new());
    let lifetime = SessionLifetime::Ephemeral;
    let ended = Op::SessionSetLifetime {
        session: first,
        lifetime,
    };
    let original = send(&mut host, ended);
    let second = host.session("x", SessionLifetime::Persistent, Vec::new());
    let refused = host.refused(Op::Undo { original });
    assert_eq!(refused, Refusal::NameTaken(second));
    // Also when undoing changes that session too.
    let tabs = vec![phux_core::block::NewTab {
        name: None,
        locked: false,
        layout: super::host::stack_of(vec![new_block(LOCAL)], 0),
    }];
    let short = host.session("short", SessionLifetime::Ephemeral, tabs);
    let tab = host.model.session(short).unwrap().tabs[0];
    let moved = Op::TabMove {
        tab,
        to: second,
        index: 0,
    };
    let original = send(&mut host, moved);
    host.ok(Op::SessionRename {
        session: second,
        name: "short".to_owned(),
    });
    let refused = host.refused(Op::Undo { original });
    assert_eq!(refused, Refusal::NameTaken(second));
}
