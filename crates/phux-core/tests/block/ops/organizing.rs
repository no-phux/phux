//! Sessions, tabs and places.

use phux_core::block::{
    Apart, CloseTarget, Delta, Event, LayoutNode, Model, NewBlock, NewTab, Op, Place, PlaceAt,
    Reach, Record, Refusal, Rule, Share, Side, Why,
};
use phux_core::{Attrs, SessionKey, SessionLifetime, Verb};

use super::host::{Host, LOCAL, beside, close, detached, new_block, new_tab, open, stack_of};
use crate::support::{INTAKE, block_key, block_mut, leaf, row, rows, tab_key};

#[test]
fn concurrent_edits_to_two_tabs_both_apply() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let c = host.block(new_tab(session));
    let d = host.block(beside(c, Side::Below));
    let (one, two) = (host.tab(a), host.tab(c));
    let seen = host.model.session(session).unwrap().clone();
    // Both clients decided on the same view. Neither names a revision.
    let share = Share::new(3000).unwrap();
    host.ok(Op::SetDivider {
        between: (a, b),
        share,
    });
    let first = host.model.tab(one).unwrap().clone();
    host.ok(Op::Swap { a: c, b: d });
    assert_eq!(
        *host.model.tab(one).unwrap(),
        first,
        "the other tab is untouched"
    );
    assert!(host.model.tab(two).unwrap().blocks().eq([d, c]));
    let now = host.model.session(session).unwrap();
    assert_eq!(
        now.revision, seen.revision,
        "a tab edit is not a session edit"
    );
    assert_eq!(now.view, seen.view + 2);
}

#[test]
fn a_request_that_changes_nothing_writes_nothing() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let tab = host.tab(a);
    for op in [
        Op::TabRename { tab, name: None },
        Op::SetFront { block: a },
        Op::Swap { a, b: a },
        Op::Place {
            block: a,
            at: PlaceAt::Edge {
                tab,
                side: Side::Left,
                share: None,
            },
        },
        Op::SessionRename {
            session,
            name: "work".to_owned(),
        },
    ] {
        let before = host.model.clone().into_rows();
        let applied = host.ok(op);
        assert!(
            applied.transition.deltas.is_empty(),
            "{:?}",
            applied.transition
        );
        assert!(applied.transition.events.is_empty());
        let after = host.model.clone().into_rows();
        assert_eq!(
            (after.sessions, after.tabs, after.blocks),
            (before.sessions, before.tabs, before.blocks)
        );
    }
}

#[test]
fn a_block_moves_between_sessions_in_one_commit() {
    let mut host = Host::new();
    let session = host.work();
    let other = host.session("other", SessionLifetime::Persistent, Vec::new());
    let a = host.block(new_tab(session));
    let target = host.block(new_tab(other));
    let bound = NewBlock {
        bound_to: Some(a),
        ..new_block(LOCAL)
    };
    let bound = host.open(bound, detached(session));
    let drawn = PlaceAt::Detached {
        session,
        why: Why::ShownWith { block: a },
    };
    let drawn = host.open(new_block(LOCAL), drawn);
    let source = host.tab(a);
    let applied = host.ok(Op::Place {
        block: a,
        at: beside(target, Side::Left),
    });
    assert_eq!(host.tab(a), host.tab(target));
    assert!(host.model.tab(source).is_none());
    for key in [a, bound, drawn] {
        assert_eq!(host.model.block(key).unwrap().session, other);
    }
    let moves = applied
        .transition
        .events
        .iter()
        .filter(|e| matches!(e, Event::Moved(_)));
    assert_eq!(moves.count(), 3);
}

fn listed(host: &Host) -> Vec<SessionKey> {
    let mut all: Vec<_> = host
        .model
        .sessions()
        .map(phux_core::block::Session::standing)
        .collect();
    all.sort_unstable();
    all.into_iter().map(|(_, key)| key).collect()
}

const fn to(session: SessionKey, before: Option<SessionKey>) -> Op {
    Op::SessionMove { session, before }
}

#[test]
fn sessions_stand_where_people_put_them() {
    let mut host = Host::new();
    let one = host.work();
    let two = host.session("two", SessionLifetime::Persistent, Vec::new());
    assert_eq!(listed(&host), [INTAKE, one, two]);
    let moved = host.ok(to(two, Some(one)));
    let touched = moved.transition.deltas.iter();
    let touched = touched.filter(|delta| matches!(delta, Delta::PutSession(_)));
    assert_eq!(touched.count(), 1, "the others stay as they are");
    let three = host.session("three", SessionLifetime::Persistent, Vec::new());
    assert_eq!(
        listed(&host),
        [INTAKE, two, one, three],
        "a new one is last"
    );
    host.ok(to(INTAKE, None));
    assert_eq!(listed(&host), [two, one, three, INTAKE]);
    // To where it stands, and in front of itself.
    for op in [to(two, Some(one)), to(one, Some(one)), to(INTAKE, None)] {
        assert!(host.ok(op).transition.deltas.is_empty());
    }
    let nowhere = SessionKey::from_bytes([9; 16]);
    let refused = host.refused(to(one, Some(nowhere)));
    assert_eq!(refused, Refusal::NotFound(Record::Session(nowhere)));
    host.forbidden = vec![(Verb::Organize, Record::Host)];
    let guest = host.refused(to(one, None));
    assert!(matches!(guest, Refusal::Unauthorized { .. }), "{guest:?}");
    host.forbidden.clear();
    // Somebody else's rename does not keep a move from being undone.
    let original = host.ok(to(three, Some(two))).operation;
    host.ok(Op::SessionRename {
        session: one,
        name: "other".to_owned(),
    });
    // To undo a move is one as well.
    host.forbidden = vec![(Verb::Organize, Record::Host)];
    let guest = host.refused(Op::Undo { original });
    assert!(matches!(guest, Refusal::Unauthorized { .. }), "{guest:?}");
    host.forbidden.clear();
    host.ok(Op::Undo { original });
    assert_eq!(listed(&host), [two, one, three, INTAKE]);
}

#[test]
fn sessions_make_room_where_no_rank_is_left() {
    let mut host = Host::new();
    let (a, last) = (host.work(), INTAKE);
    let b = host.session("b", SessionLifetime::Persistent, Vec::new());
    host.ok(to(last, None));
    for turn in 0..40 {
        // Always into the one gap in front of the last but one.
        let (mover, other) = if turn % 2 == 0 { (a, b) } else { (b, a) };
        host.ok(to(mover, Some(other)));
        host.ok(to(mover, Some(last)));
        assert_eq!(listed(&host), [other, mover, last], "turn {turn}");
    }
}

#[test]
fn a_bound_pair_is_never_split_between_sessions() {
    let mut host = Host::new();
    let session = host.work();
    let other = host.session("other", SessionLifetime::Persistent, Vec::new());
    let target = host.block(new_tab(other));
    let a = host.block(beside(target, Side::Left));
    let bound = NewBlock {
        bound_to: Some(a),
        ..new_block(LOCAL)
    };
    let bound = host.open(bound, detached(other));
    let why = Why::ShownWith { block: a };
    let drawn = PlaceAt::Detached {
        session: other,
        why,
    };
    let drawn = host.open(new_block(LOCAL), drawn);

    // A bound block with a spot of its own is not left behind.
    host.ok(Op::Place {
        block: bound,
        at: beside(a, Side::Below),
    });
    let back = Op::Place {
        block: a,
        at: new_tab(session),
    };
    assert_eq!(
        host.refused(back),
        Refusal::Bound {
            block: bound,
            to: a
        }
    );
    let alone = Op::Place {
        block: bound,
        at: new_tab(session),
    };
    assert_eq!(
        host.refused(alone),
        Refusal::Bound {
            block: bound,
            to: a
        }
    );
    // The tab takes both, and the detached one follows.
    let tab = host.tab(a);
    host.ok(Op::TabMove {
        tab,
        to: session,
        index: 0,
    });
    for key in [a, bound, drawn, target] {
        assert_eq!(host.model.block(key).unwrap().session, session);
    }
    // Not when the other half is in a different tab.
    host.ok(Op::Place {
        block: bound,
        at: new_tab(session),
    });
    let split = Op::TabMove {
        tab,
        to: other,
        index: 0,
    };
    assert_eq!(
        host.refused(split),
        Refusal::Bound {
            block: bound,
            to: a
        }
    );
    host.ok(Op::Place {
        block: bound,
        at: detached(session),
    });
    host.ok(Op::Place {
        block: a,
        at: detached(session),
    });
    host.ok(Op::Place {
        block: bound,
        at: new_tab(session),
    });
    let of_child = host.tab(bound);
    host.ok(Op::TabMove {
        tab: of_child,
        to: other,
        index: 9,
    });
    assert_eq!(
        host.model.block(a).unwrap().session,
        other,
        "a detached parent follows too"
    );
}

#[test]
fn an_ephemeral_session_ends_when_its_last_block_leaves() {
    let mut host = Host::new();
    let session = host.work();
    let tabs = vec![NewTab {
        name: None,
        locked: false,
        layout: stack_of(vec![new_block(LOCAL)], 0),
    }];
    let short = host.session("short", SessionLifetime::Ephemeral, tabs);
    let block = host.model.blocks_of(short).next().unwrap().key;
    host.ok(Op::Place {
        block,
        at: new_tab(session),
    });
    assert!(host.model.session(short).is_none());
    let empty = Op::SessionCreate {
        name: "empty".to_owned(),
        lifetime: SessionLifetime::Ephemeral,
        attrs: Attrs::default(),
        tabs: Vec::new(),
    };
    assert!(matches!(host.refused(empty), Refusal::Breaks(b) if b.rule == Rule::EphemeralEmpty));
}

#[test]
fn closing_what_keeps_an_ephemeral_session_ends_it_at_once() {
    let mut host = Host::new();
    let short = host.session("short", SessionLifetime::Persistent, Vec::new());
    let a = host.block(new_tab(short));
    let b = host.block(beside(a, Side::Right));
    let lifetime = SessionLifetime::Ephemeral;
    let ephemeral = |session| Op::SessionSetLifetime { session, lifetime };
    host.ok(ephemeral(short));
    let kept = host.ok(close(CloseTarget::Block(a), 5000)).reply.closing;
    host.expire(kept.expect("what leaves some behind can be undone").close);
    let last = host.ok(close(CloseTarget::Block(b), 5000)).reply.closing;
    assert!(last.is_none() && host.model.session(short).is_none());

    let short = host.session("short", SessionLifetime::Persistent, Vec::new());
    let c = host.block(new_tab(short));
    host.ok(ephemeral(short));
    let last = host.ok(close(CloseTarget::Tab(host.tab(c)), 5000));
    assert!(last.reply.closing.is_none() && host.model.session(short).is_none());
}

#[test]
fn names_and_places_are_checked_before_anything_changes() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let loose = host.block(detached(session));
    let named = |name: &str| Op::SessionRename {
        session,
        name: name.to_owned(),
    };
    assert_eq!(host.refused(named("intake")), Refusal::NameTaken(INTAKE));
    for name in ["right", "a:b", "@7", "#x", "%claude", "=", "box/@7"] {
        let no = Refusal::NameReserved(name.to_owned());
        assert_eq!(host.refused(named(name)), no);
    }
    assert!(matches!(host.refused(named(" ")), Refusal::Breaks(_)));
    let at = beside(loose, Side::Left);
    assert_eq!(
        host.refused(Op::Place { block: a, at }),
        Refusal::NoPlace(loose)
    );
    let at = beside(a, Side::Left);
    assert!(matches!(
        host.refused(Op::Place { block: a, at }),
        Refusal::Invalid(_)
    ));
    assert_eq!(
        host.refused(Op::Swap { a, b: loose }),
        Refusal::NoPlace(loose)
    );
    let shown = PlaceAt::Detached {
        session,
        why: Why::ShownWith { block: loose },
    };
    let at = shown;
    assert!(
        matches!(host.refused(Op::Place { block: loose, at }), Refusal::Breaks(b) if matches!(b.rule, Rule::ShownNowhere(_)))
    );
    let gone = Op::SetFront {
        block: block_key(9),
    };
    assert_eq!(
        host.refused(gone),
        Refusal::NotFound(Record::Block(block_key(9)))
    );
    let ephemeral = SessionLifetime::Ephemeral;
    assert_eq!(
        host.refused(Op::SessionSetLifetime {
            session: INTAKE,
            lifetime: ephemeral
        }),
        Refusal::Intake
    );
}

#[test]
fn a_move_needs_permission_for_everything_it_takes() {
    let mut host = Host::new();
    let session = host.work();
    let other = host.session("other", SessionLifetime::Persistent, Vec::new());
    let a = host.block(new_tab(session));
    let bound = NewBlock {
        bound_to: Some(a),
        ..new_block(LOCAL)
    };
    let bound = host.open(bound, detached(session));
    for on in [
        Record::Block(bound),
        Record::Session(other),
        Record::Tab(host.tab(a)),
    ] {
        host.forbidden = vec![(Verb::Organize, on.clone())];
        let refused = host.refused(Op::Place {
            block: a,
            at: new_tab(other),
        });
        assert_eq!(
            refused,
            Refusal::Unauthorized {
                verb: Verb::Organize,
                on,
                bound_to: None
            }
        );
    }
}

/// A model where one record needs something this build lacks.
fn newer(change: impl FnOnce(&mut phux_core::block::Rows)) -> Host {
    let mut all = rows(vec![row(5000, leaf(1), leaf(2)), leaf(3)], &[4]);
    all.sessions[1].needs.clear();
    change(&mut all);
    let mut host = Host::new();
    host.model = Model::load(all).unwrap();
    host
}

#[test]
fn a_record_from_a_newer_build_is_closed_but_not_changed() {
    let needs = || std::collections::BTreeSet::from(["later".to_owned()]);
    let one = block_key(1);
    let mut host = newer(|all| {
        block_mut(all, 1).needs = needs();
        all.tabs[1].needs = needs();
        block_mut(all, 4).needs = needs();
        block_mut(all, 4).detached = Some(
            crate::support::detached(Why::ShownWith {
                block: block_key(2),
            })
            .into(),
        );
    });
    for op in [
        Op::BlockRename {
            block: one,
            name: None,
            apart: None,
        },
        Op::SetReach {
            block: one,
            reach: Reach::OwnerOnly,
        },
        Op::Place {
            block: one,
            at: detached(crate::support::session_key(1)),
        },
        Op::TabRename {
            tab: tab_key(2),
            name: None,
        },
        Op::Place {
            block: block_key(2),
            at: beside(block_key(3), Side::Left),
        },
        open(new_block(LOCAL), beside(block_key(3), Side::Left)),
    ] {
        assert!(matches!(host.refused(op), Refusal::TooNew { .. }));
    }
    // What another block forces on it still happens.
    host.ok(close(CloseTarget::Block(block_key(2)), 0));
    let place = host.model.place(block_key(4)).unwrap();
    assert!(matches!(place, Place::Detached(d) if d.why == Why::NotPlaced.into()));
    host.ok(close(CloseTarget::Block(one), 0));
    host.ok(close(CloseTarget::Tab(tab_key(2)), 0));
}

#[test]
fn an_edit_whose_row_could_not_be_read_again_is_refused() {
    let nested = (0..252).fold(serde_json::json!(1), |inner, _| serde_json::json!([inner]));
    let mut host = newer(|all| {
        let LayoutNode::Leaf(_) = &all.tabs[1].layout else {
            panic!()
        };
        let mut leaf = serde_json::to_value(&all.tabs[1].layout).unwrap();
        leaf["leaf"]["later"] = nested;
        all.tabs[1].layout = serde_json::from_value(leaf).unwrap();
    });
    // The stack holds an unknown field nested almost to the limit. Every
    // divider above it pushes that field two levels down.
    let before = host.model.clone();
    let edge = PlaceAt::Edge {
        tab: tab_key(2),
        side: Side::Left,
        share: None,
    };
    let refused = host.refused(open(new_block(LOCAL), edge));
    let record = Record::Tab(tab_key(2));
    assert!(
        matches!(&refused, Refusal::Unwritable { record: r, .. } if *r == record),
        "{refused}"
    );
    assert_eq!(host.model, before);
    let rename = Op::TabRename {
        tab: tab_key(2),
        name: Some("still editable".to_owned()),
    };
    let original = host.ok(rename).operation;
    host.ok(Op::Undo { original });
}

#[test]
fn a_change_whose_undo_has_no_room_is_made_without_one() {
    let nested = (0..248).fold(serde_json::json!(1), |inner, _| serde_json::json!([inner]));
    let mut host = newer(|all| {
        let mut layout = serde_json::to_value(&all.tabs[0].layout).unwrap();
        layout["split"]["second"]["leaf"]["later"] = nested;
        all.tabs[0].layout = serde_json::from_value(layout).unwrap();
    });
    let share = Share::new(10).unwrap();
    let between = (block_key(1), block_key(2));
    let original = host.ok(Op::SetDivider { between, share }).operation;
    assert_eq!(host.refused(Op::Undo { original }), Refusal::NothingToUndo);
}

#[test]
fn a_tab_goes_where_it_is_told() {
    let mut host = Host::new();
    let session = host.work();
    let tabs = [0, 1, 2].map(|_| {
        let block = host.block(new_tab(session));
        host.tab(block)
    });
    let [a, b, c] = tabs;
    for (tab, index, order) in [(a, 1, [b, a, c]), (c, 0, [c, b, a]), (c, 99, [b, a, c])] {
        host.ok(Op::TabMove {
            tab,
            to: session,
            index,
        });
        assert_eq!(host.model.session(session).unwrap().tabs, order);
    }
    let first = PlaceAt::NewTab {
        session,
        index: Some(0),
        name: Some("first".to_owned()),
    };
    let opened = host.ok(open(new_block(LOCAL), first));
    let tab = opened.reply.tabs[0];
    assert_eq!(host.model.session(session).unwrap().tabs[0], tab);
    assert_eq!(host.model.tab(tab).unwrap().name.as_deref(), Some("first"));
}

/// A name that only begins so is somebody's own.
#[test]
fn a_name_made_apart_is_known() {
    for name in ["claude", "Claude", "claude-2", "claude-10"] {
        assert!(Apart::makes("claude", name), "{name}");
    }
    for name in ["claude tests", "claude-", "claude-x", "claude2", "a-2", ""] {
        assert!(!Apart::makes("claude", name), "{name}");
    }
}

/// Two blocks of one name can't be told apart by it.
#[test]
fn a_block_is_named_apart_from_all_others() {
    let mut host = Host::new();
    let session = host.work();
    let mut block = || host.block(new_tab(session));
    let [a, b, c] = [block(), block(), block()];
    let mut named = |block, name: &str, apart| {
        let name = Some(name.to_owned());
        host.ok(Op::BlockRename { block, name, apart });
        host.model.block(block).unwrap().name.clone().unwrap()
    };
    let had = |had: &str| {
        let had = Some(had.to_owned()).filter(|had| !had.is_empty());
        Some(Apart { had })
    };
    assert_eq!(named(a, "claude", had("")), "claude");
    assert_eq!(named(b, "claude", had("")), "claude-2");
    assert_eq!(named(c, "Claude", had("")), "Claude-3");
    // Each keeps its own, also when a lower one is free again.
    assert_eq!(named(a, "codex", had("claude")), "codex");
    assert_eq!(named(c, "claude", had("Claude-3")), "Claude-3");
    assert_eq!(named(a, "claude", had("codex")), "claude");
    // A person may call two alike. The next one to be named apart leaves.
    assert_eq!(named(a, "claude-2", None), "claude-2");
    assert_eq!(named(b, "claude", had("claude-2")), "claude");
    // This is no number.
    assert_eq!(named(a, "claude-x", None), "claude-x");
    assert_eq!(named(a, "claude", had("claude-x")), "claude-2");
    // What somebody else chose stays, however late it came.
    assert_eq!(named(a, "mine", None), "mine");
    assert_eq!(named(a, "claude", had("claude-2")), "mine");
    assert_eq!(named(a, "claude", had("")), "mine");
}
