//! What a window holds for a session outlives showing another one: its
//! dragged dividers and the tab each slot shows come back with the session,
//! and go only when the session does.

use phux_client_core::layout::wire::{EntryBinding, HandleMap, to_protocol};
use phux_client_core::layout::{ArrangementDoc, Group, LayoutNode, LayoutState, Slot, SplitDir};
use phux_client_runtime::Client;
use phux_client_runtime::control::ControlPlane;
use phux_protocol::ResourceKind;
use phux_protocol::caps::ServerCapabilities;
use phux_protocol::ids::{
    ArrangementKey, AuthorityId, ResourceId, ResourceKey, Revision, SessionId, SessionKey,
};
use phux_protocol::wire::frame::{
    ArrangementOwner, ArrangementValue, CommandValue, OrganizationPage, ResourceRecord,
    SessionRecord,
};
use rune::Runtime;

use crate::desk::Desk;
use crate::test_support::drive::poll_at;
use crate::test_support::terminal::{DURABLE_AUTHORITY, Replica, organized};
use crate::wire_fixture::answer;

const TERMINALS: u32 = 5;

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

/// A key of sixteen `byte`s.
fn bytes<K>(new: impl Fn([u8; 16]) -> Option<K>, byte: u8) -> K {
    let Some(key) = new([byte; 16]) else {
        panic!("a nonzero key")
    };
    key
}

/// Session `n`'s durable key, as the organized fixture server names it.
fn session(n: u8) -> SessionKey {
    bytes(SessionKey::new, n)
}

fn arrangement(n: u8) -> ArrangementKey {
    bytes(ArrangementKey::new, 0x30 + n)
}

/// The session the fixture deals terminal `n` to: odd ones home, even away.
fn session_of(n: u32) -> u8 {
    if n % 2 == 1 { 1 } else { 2 }
}

fn records(sessions: &[u8]) -> Vec<ResourceRecord> {
    (1..=TERMINALS)
        .filter(|n| sessions.contains(&session_of(*n)))
        .map(|n| {
            let byte = 0x40 + u8::try_from(n).unwrap_or_default();
            let key = bytes(ResourceKey::new, byte);
            ResourceRecord::new(key, session(session_of(n)), Revision::new(1))
                .with_live(Some(id(n)))
                .with_kind(ResourceKind::Terminal)
        })
        .collect()
}

fn split(group: u8, left: u32, right: u32) -> Group {
    Group::with_id(
        [group; 16],
        "tab".to_owned(),
        LayoutState {
            tree: Some(LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio: 0.5,
                left: Box::new(LayoutNode::Leaf(id(left))),
                right: Box::new(LayoutNode::Leaf(id(right))),
            }),
            ..LayoutState::default()
        },
    )
}

/// The organization as the server holds it with `sessions` alive, at
/// `revision`.
fn organize(client: &Client, sessions: &[u8], revision: u64) {
    let Some(request) = client.with_control(ControlPlane::refresh_organization) else {
        panic!("an organized server")
    };
    let record = |n: u8, name: &str, members: u32| {
        SessionRecord::new(session(n), name, Revision::new(revision))
            .with_members(members)
            .with_arrangement(Some(arrangement(n)))
            .with_live(Some(SessionId::new(u32::from(n))))
    };
    let all = [record(1, "budget", 3), record(2, "s2", 2)];
    let alive = all
        .into_iter()
        .zip([1, 2])
        .filter(|(_, n)| sessions.contains(n))
        .map(|(record, _)| record)
        .collect();
    let authority = bytes(AuthorityId::new, DURABLE_AUTHORITY[0]);
    let page = OrganizationPage::new(authority, Revision::new(revision), 0)
        .with_sessions(alive)
        .with_resources(records(sessions));
    answer(
        client,
        request,
        CommandValue::OrganizationPage(Box::new(page)),
    );
}

/// Give session `n` the stored arrangement `doc`.
fn arrange(client: &Client, n: u8, doc: &ArrangementDoc) {
    let key = arrangement(n);
    let Some(request) = client.with_control(|control| control.fetch_arrangement(key)) else {
        panic!("an organized server")
    };
    let records = records(&[n]);
    let handles = HandleMap::from_pairs(records.iter().map(|r| (r.key, r.live.clone())));
    let Ok(document) = to_protocol(doc, &handles, &EntryBinding::default()) else {
        panic!("a document of session {n}'s terminals")
    };
    let owner = ArrangementOwner::Session(session(n));
    let value = ArrangementValue::new(key, owner, Revision::new(1), document);
    answer(client, request, CommandValue::Arrangement(Box::new(value)));
}

/// Home (`budget`) has terminal 1 beside a slot of 3 and 5; the other
/// session (`s2`) splits 2 and 4. The window shows home.
fn window() -> (Replica, Runtime<Desk>) {
    let capabilities = organized(ServerCapabilities::new());
    let replica = Replica::spread(80, 24, TERMINALS, 2, capabilities);
    organize(&replica.client, &[1, 2], 2);
    let mut home = ArrangementDoc::from_groups(vec![split(1, 1, 3)]);
    home.slots.push(Slot {
        strip: vec![id(3), id(5)],
        default: 0,
        shown: 0,
    });
    arrange(&replica.client, 1, &home);
    let away = ArrangementDoc::from_groups(vec![split(2, 2, 4)]);
    arrange(&replica.client, 2, &away);
    let _ = replica.client.take_outbound();
    let desk = replica.window();
    let mut rt = crate::test_support::app(desk, crate::test_support::SIZE, 1.0);
    go(&mut rt, 1, "budget");
    (replica, rt)
}

fn step(rt: &mut Runtime<Desk>) {
    for _ in 0..3 {
        poll_at(rt, 1.0);
    }
}

/// Show `terminal` of `session`, as picking it in Sessions does.
fn go(rt: &mut Runtime<Desk>, terminal: u32, session: &str) {
    rt.update(|d, _| d.show(&id(terminal), session));
    step(rt);
    assert_eq!(rt.state.shown_resource(), Some(&id(terminal)));
}

/// The arrangement the phone draws its map of panes from.
fn tree(rt: &Runtime<Desk>) -> &LayoutNode {
    let phone = rt.state.phone.as_ref();
    phone
        .and_then(|phone| phone.tree.as_ref())
        .unwrap_or_else(|| panic!("no arrangement"))
}

/// The panes of the two halves; every arrangement here is one split.
fn on_screen(rt: &Runtime<Desk>) -> Vec<ResourceId> {
    match tree(rt) {
        LayoutNode::Split { left, right, .. } => [left, right]
            .into_iter()
            .filter_map(|half| match &**half {
                LayoutNode::Leaf(id) => Some(id.clone()),
                LayoutNode::Split { .. } => None,
            })
            .collect(),
        LayoutNode::Leaf(id) => vec![id.clone()],
    }
}

/// The root divider, as the map draws it.
fn divider(rt: &Runtime<Desk>) -> f32 {
    match tree(rt) {
        LayoutNode::Split { ratio, .. } => *ratio,
        LayoutNode::Leaf(id) => panic!("no split: {id}"),
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-6
}

/// Move home's divider and show its slot's second tab, the keyboard back
/// on the first pane.
fn make_home_this_windows_own(rt: &mut Runtime<Desk>) {
    assert_eq!(on_screen(rt), [id(1), id(3)]);
    rt.update(|d, _| d.set_divider(&[], 0.3));
    rt.update(|d, _| d.focus_pane(&id(3)));
    step(rt);
    rt.update(|d, _| d.cycle_slot_tab(1));
    step(rt);
    rt.update(|d, _| d.focus_pane(&id(1)));
    step(rt);
    assert_eq!(on_screen(rt), [id(1), id(5)]);
    assert!(near(divider(rt), 0.3));
}

#[test]
fn showing_another_session_and_returning_restores_dividers_and_slot_tabs() {
    let (_replica, mut rt) = window();
    make_home_this_windows_own(&mut rt);
    for _ in 0..3 {
        go(&mut rt, 2, "s2");
        assert_eq!(on_screen(&rt), [id(2), id(4)]);
        assert!(near(divider(&rt), 0.5), "home's ratio is not this one's");
        go(&mut rt, 1, "budget");
        assert_eq!(on_screen(&rt), [id(1), id(5)], "the slot's chosen tab");
        assert!(near(divider(&rt), 0.3), "the divider where it was left");
    }
}

#[test]
fn each_session_keeps_its_own_divider() {
    let (_replica, mut rt) = window();
    make_home_this_windows_own(&mut rt);
    go(&mut rt, 2, "s2");
    rt.update(|d, _| d.set_divider(&[], 0.7));
    go(&mut rt, 1, "budget");
    assert!(near(divider(&rt), 0.3));
    go(&mut rt, 2, "s2");
    assert!(near(divider(&rt), 0.7));
}

#[test]
fn a_session_that_is_gone_takes_what_the_window_held_for_it() {
    let (replica, mut rt) = window();
    make_home_this_windows_own(&mut rt);
    go(&mut rt, 2, "s2");
    let held = |rt: &Runtime<Desk>| {
        let connection = &rt.state.connection;
        (
            connection.divider.held_away(),
            connection.slot_choice.sessions(),
        )
    };
    assert_eq!(held(&rt), (1, 1), "home's ratios and its slot's tab wait");
    organize(&replica.client, &[2], 3);
    step(&mut rt);
    assert_eq!(held(&rt), (0, 0));
}
