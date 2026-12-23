//! What a client older than 2.0 needs, through the server's adapter.

use phux_core::block::{
    ArrangedTab, BlockKey, Caller, CloseTarget, Command, Event, Gone, Home, Op, Party, Place,
    Refusal, RemoteEntry, Rule, Side, TabKey, Why,
};
use phux_core::{Actor, PrincipalId, Revision, SessionKey, SessionLifetime};

use super::host::{Host, LOCAL, beside, close, new_block, new_tab, owner};
use crate::support::{block_key, leaf, row, stack, tab_key};

fn seen(host: &Host, session: SessionKey) -> Vec<(TabKey, Revision)> {
    let tabs = &host.model.session(session).unwrap().tabs;
    tabs.iter()
        .map(|tab| (*tab, host.model.tab(*tab).unwrap().revision))
        .collect()
}

fn alone(key: TabKey, block: BlockKey) -> ArrangedTab {
    let layout = phux_core::block::LayoutNode::Leaf(block.into());
    ArrangedTab {
        key,
        name: None,
        layout,
    }
}

#[test]
fn a_whole_layout_replaces_every_tab_and_keeps_the_ids_it_chose() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(beside(a, Side::Right));
    let c = host.block(new_tab(session));
    let (one, two) = (host.tab(a), host.tab(c));
    let arrange = |host: &Host, tabs| Op::SessionArrange {
        session,
        seen: seen(host, session),
        tabs,
        remote: Vec::new(),
    };
    let chosen = tab_key(0x77);
    let tabs = vec![alone(chosen, b), alone(one, a)];
    let op = arrange(&host, tabs.clone());
    assert!(
        matches!(host.refused(op.clone()), Refusal::Invalid(_)),
        "not for 2.0 clients"
    );
    host.line1 = true;
    host.ok(op.clone());
    assert_eq!(host.model.session(session).unwrap().tabs, [chosen, one]);
    assert_eq!((host.tab(b), host.tab(a)), (chosen, one));
    assert!(host.model.tab(two).is_none());
    let place = host.model.place(c).unwrap();
    assert!(matches!(place, Place::Detached(d) if d.why == Why::NotPlaced.into()));
    // It was made for a layout that is no longer there.
    assert!(matches!(host.refused(op), Refusal::ChangedSince(_)));
    // Exactly what is there already changes nothing.
    let same = arrange(&host, tabs);
    assert!(host.ok(same).transition.deltas.is_empty());

    // A block goes back in, and is in one place.
    let back = arrange(&host, vec![alone(chosen, b), alone(one, a), alone(two, c)]);
    host.ok(back);
    assert_eq!(host.tab(c), two);
    let twice = arrange(&host, vec![alone(chosen, b), alone(one, b)]);
    assert!(
        matches!(host.refused(twice), Refusal::Breaks(broken) if matches!(broken.rule, Rule::PlacedTwice(_)))
    );
}

#[test]
fn a_whole_layout_respects_locks_closes_and_what_it_can_not_say() {
    let mut host = Host::new();
    host.line1 = true;
    let session = host.work();
    let a = host.block(new_tab(session));
    let b = host.block(new_tab(session));
    let (one, two) = (host.tab(a), host.tab(b));
    host.ok(Op::TabLock {
        tab: one,
        locked: true,
    });
    let arrange = |host: &Host, tabs| Op::SessionArrange {
        session,
        seen: seen(host, session),
        tabs,
        remote: Vec::new(),
    };
    let gone = arrange(&host, vec![alone(two, b)]);
    assert_eq!(host.refused(gone), Refusal::TabLocked(one));
    let named = ArrangedTab {
        name: Some("x".to_owned()),
        ..alone(one, a)
    };
    host.ok(arrange(&host, vec![named, alone(two, b)]));
    assert!(
        host.model.tab(one).unwrap().locked,
        "it can't say so, so it stays"
    );

    let pending = host.ok(close(CloseTarget::Tab(two), 5000)).operation;
    let into = arrange(&host, vec![alone(two, a), alone(one, b)]);
    assert_eq!(host.refused(into), Refusal::Closing(pending));
    let other = host.session("other", SessionLifetime::Persistent, Vec::new());
    let c = host.block(new_tab(other));
    let foreign = arrange(
        &host,
        vec![alone(one, a), alone(two, b), alone(host.tab(c), c)],
    );
    assert!(matches!(host.refused(foreign), Refusal::Invalid(_)));
}

#[test]
fn what_an_old_client_can_not_have_kept_is_kept_for_it() {
    let mut host = Host::new();
    host.line1 = true;
    let mut rows = crate::support::rows(vec![row(3000, leaf(1), stack(&[2, 3], 1))], &[]);
    let mut tab = serde_json::to_value(&rows.tabs[0]).unwrap();
    tab["layout"]["split"]["later"] = serde_json::json!("x");
    tab["later"] = serde_json::json!("y");
    rows.tabs[0] = serde_json::from_value(tab).unwrap();
    host.model = crate::support::load(rows);
    let (session, key) = (crate::support::session_key(1), tab_key(1));
    let before = host.model.tab(key).unwrap().clone();
    let layout = row(3000, leaf(1), stack(&[2, 3], 1));
    let tabs = vec![ArrangedTab {
        key,
        name: Some("new".to_owned()),
        layout,
    }];
    host.ok(Op::SessionArrange {
        session,
        seen: seen(&host, session),
        tabs,
        remote: Vec::new(),
    });
    let after = host.model.tab(key).unwrap();
    assert_eq!(
        (&after.layout, &after.extra),
        (&before.layout, &before.extra)
    );
}

#[test]
fn an_old_client_keeps_its_names_and_its_retries() {
    let mut host = Host::new();
    let named = |name: &str| Op::SessionCreate {
        name: name.to_owned(),
        lifetime: SessionLifetime::Persistent,
        attrs: phux_core::Attrs::default(),
        tabs: Vec::new(),
    };
    assert_eq!(
        host.refused(named("right")),
        Refusal::NameReserved("right".to_owned())
    );
    host.line1 = true;
    let operation = host.operation();
    let command = Command {
        operation,
        op: named("right"),
    };
    let made = host.send(&owner(), &command).unwrap();
    let actor = Actor {
        principal: PrincipalId::Credential("ci".to_owned()),
        ..Actor::owner()
    };
    let other = Caller { actor, ..owner() };
    let heard = host.send(&other, &command).unwrap();
    assert!(heard.replayed);
    assert_eq!(heard.reply, made.reply);
    host.line1 = false;
    assert_eq!(host.send(&other, &command).unwrap_err(), Refusal::Reused);
}

#[test]
fn an_old_layout_may_bring_and_drop_remote_entries() {
    let mut host = Host::new();
    host.line1 = true;
    let session = host.work();
    let a = host.block(new_tab(session));
    let one = host.tab(a);
    let entry = |n: u8, old_id| RemoteEntry {
        key: block_key(n),
        made_by: new_block(LOCAL).made_by,
        host_name: "far".to_owned(),
        old_id,
    };
    let arrange = |host: &Host, tabs, remote| Op::SessionArrange {
        session,
        seen: seen(host, session),
        tabs,
        remote,
    };
    let (two, x, y) = (tab_key(0x77), block_key(0xf1), block_key(0xf2));
    let stacked = ArrangedTab {
        key: two,
        name: None,
        layout: stack(&[0xf1, 0xf2], 1),
    };
    let both = vec![alone(one, a), stacked];
    let op = arrange(&host, both.clone(), vec![entry(0xf1, 7), entry(0xf2, 8)]);
    let made = host.ok(op);
    assert!(made.effects.is_empty(), "nothing is asked of that host");
    let block = host.model.block(x).unwrap();
    let home = Home::Unmatched {
        host_name: "far".to_owned(),
        old_id: 7,
    };
    assert_eq!(
        (&block.home, block.borrowed, host.tab(x)),
        (&home, true, two)
    );
    assert_eq!(block.started_by.party, Party::Unknown.into());
    assert!(host.alias(y) > host.alias(x));

    // Sent again it changes nothing; pointed elsewhere it is the same entry.
    let same = arrange(&host, both.clone(), vec![entry(0xf1, 7), entry(0xf2, 8)]);
    assert!(host.ok(same).transition.deltas.is_empty());
    let alias = host.alias(x);
    let turned = arrange(&host, both.clone(), vec![entry(0xf1, 9), entry(0xf2, 8)]);
    host.ok(turned);
    let block = host.model.block(x).unwrap();
    assert!(matches!(block.home, Home::Unmatched { old_id: 9, .. }));
    assert_eq!(block.alias, alias);

    // What the list and the layout disagree about is refused.
    for remote in [vec![entry(0xf1, 9)], vec![]] {
        let wrong = arrange(&host, both.clone(), remote);
        assert!(matches!(host.refused(wrong), Refusal::Invalid(_)));
    }
    let extra = arrange(&host, vec![alone(one, a)], vec![entry(0xf1, 9)]);
    assert!(matches!(host.refused(extra), Refusal::Invalid(_)));
    let mut taken = entry(0, 1);
    taken.key = a;
    let taken = arrange(&host, vec![alone(one, a)], vec![taken]);
    assert_eq!(host.refused(taken), Refusal::AlreadyHere(a));

    // Left out, it goes, and its host hears nothing.
    let left = arrange(
        &host,
        vec![alone(one, a), alone(two, y)],
        vec![entry(0xf2, 8)],
    );
    let gone = host.ok(left);
    assert!(
        gone.transition
            .events
            .contains(&Event::Left(x, Gone::Unshown))
    );
    assert!(gone.effects.is_empty() && host.model.owed().count() == 0);
    let none = arrange(&host, vec![alone(one, a)], Vec::new());
    host.ok(none);
    assert_eq!(host.model.blocks().count(), 1);
}

#[test]
fn an_old_client_may_lock_a_tab_whose_last_block_is_stopping() {
    let mut host = Host::new();
    let session = host.work();
    let a = host.block(new_tab(session));
    let (tab, run) = (host.tab(a), host.run(a));
    let stop = |block, run| Op::StopRun {
        block,
        run,
        force: false,
    };
    host.ok(stop(a, run));
    let lock = |locked| Op::TabLock { tab, locked };
    assert_eq!(host.refused(lock(true)), Refusal::NothingToLock(tab));
    host.line1 = true;
    host.ok(lock(true));

    // Nor is it more than that: a lock still counts one that is stopping as
    // gone when another leaves.
    host.ok(lock(false));
    let b = host.block(beside(a, phux_core::block::Side::Right));
    host.ok(lock(true));
    let leave = Op::Place {
        block: b,
        at: super::host::detached(session),
    };
    assert_eq!(host.refused(leave), Refusal::TabLocked(tab));
    // And one that is closing is nothing to lock.
    host.ok(lock(false));
    host.ok(close(CloseTarget::Tab(tab), 5000));
    assert!(host.try_as(&owner(), lock(true)).is_err());
}

#[test]
fn only_an_old_client_has_a_session_wait_again() {
    let mut host = Host::new();
    let session = host.work();
    let wait = Op::SessionAwait { session };
    assert!(matches!(host.refused(wait.clone()), Refusal::Invalid(_)));
    host.line1 = true;
    host.ok(wait);
    let row = host.model.session(session).unwrap();
    assert!(row.awaiting);
    let expected = row.revision;
    host.ok(Op::SessionAccept { session, expected });
    assert!(!host.model.session(session).unwrap().awaiting);
}
