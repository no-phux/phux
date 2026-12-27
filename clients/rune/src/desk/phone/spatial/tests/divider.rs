//! Native divider commits are private to a Desk, not optimistic server writes.

use super::fixture::{fixture, outbound, poll, stored};
use super::*;
use phux_client_core::layout::ArrangementDoc;
use phux_client_runtime::Client;
use phux_protocol::wire::frame::{Command, FrameKind};

mod continuity;
mod geometry;
mod keys;
mod ownership;

/// Ordinary shared edits preserve entry identities, like native writers do.
/// The general spatial fixture mints fresh entries for each installation;
/// that is a real topology replacement to the runtime's per-fold clock.
fn install(client: &Client, doc: &ArrangementDoc, revision: u64) {
    use phux_client_core::layout::wire::to_protocol;
    use phux_protocol::{
        ids::Revision,
        wire::frame::{ArrangementOwner, ArrangementValue, CommandValue},
    };
    let org = client.organization();
    let session = org.sessions()[0].key;
    let key = org.sessions()[0].arrangement.unwrap();
    let binding = org
        .arrangement_document(&session)
        .map_or_default(|(_, _, _, binding)| binding);
    let document = to_protocol(doc, org.handles(), &binding).unwrap();
    let request = client
        .with_control(|control| control.fetch_arrangement(key))
        .unwrap();
    let value = ArrangementValue::new(
        key,
        ArrangementOwner::Session(session),
        Revision::new(revision),
        document,
    );
    crate::wire_fixture::answer(client, request, CommandValue::Arrangement(Box::new(value)));
}

fn root_ratio(tree: &LayoutNode) -> f32 {
    let LayoutNode::Split { ratio, .. } = tree else {
        panic!("not a split: {tree:?}")
    };
    *ratio
}

/// The ratio the phone's own tree holds for the group in front.
fn ratio(rt: &rune::Runtime<Desk>) -> f32 {
    let phone = rt.state.phone.as_ref().expect("phone");
    root_ratio(phone.tree.as_ref().expect("layout"))
}

fn at(client: &Client, ratio: f32) -> ArrangementDoc {
    let mut changed = stored(client);
    let Some(LayoutNode::Split { ratio: r, .. }) = changed.groups[0].state.tree.as_mut() else {
        panic!("split")
    };
    *r = ratio;
    changed
}

fn no_write(client: &Client, rt: &rune::Runtime<Desk>) {
    assert!(
        rt.state.connection.layout_ops.is_empty(),
        "no operation/receipt"
    );
    assert!(!rt.state.splits_waiting(), "no optimistic echo polling");
    for frame in outbound(client) {
        assert!(
            !matches!(
                frame,
                FrameKind::Command {
                    command: Command::ArrangementReplace { .. },
                    ..
                }
            ),
            "local resize sent {frame:?}"
        );
    }
}

#[test]
fn a_private_ratio_survives_shared_ratio_updates() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.3));
    assert!((ratio(&rt) - 0.3).abs() < 1e-6);
    no_write(&client, &rt);
    install(&client, &at(&client, 0.6), 2);
    poll(&mut rt);
    assert!(
        (ratio(&rt) - 0.3).abs() < 1e-6,
        "no echo or timeout ownership"
    );
    assert!(
        (root_ratio(stored(&client).groups[0].state.tree.as_ref().unwrap()) - 0.6).abs() < 1e-6
    );
    no_write(&client, &rt);
}

#[test]
fn two_windows_on_one_arrangement_resize_independently_in_both_orders() {
    let (client, mut a) = fixture(true);
    let (peer, mut b) = fixture(true);
    install(&peer, &stored(&client), 2);
    poll(&mut b);
    a.update(|d, _| d.set_divider(&[], 0.35));
    poll(&mut b);
    assert!((ratio(&a) - 0.35).abs() < 1e-6);
    assert!((ratio(&b) - 0.25).abs() < 1e-6);
    b.update(|d, _| d.set_divider(&[], 0.65));
    poll(&mut a);
    assert!((ratio(&b) - 0.65).abs() < 1e-6);
    assert!((ratio(&a) - 0.35).abs() < 1e-6);
    no_write(&client, &a);
    no_write(&peer, &b);
    assert_eq!(stored(&client), stored(&peer));
}

#[test]
fn focus_viewport_and_group_metadata_keep_private_geometry() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    rt.update(|d, _| d.focus_pane(&id(2)));
    poll(&mut rt);
    rt.set_viewport((852.0, 393.0), 2.0);
    let mut doc = stored(&client);
    doc.groups[0].name = "renamed".into();
    doc.groups.swap(0, 1);
    doc.active = 1;
    install(&client, &doc, 2);
    poll(&mut rt);
    assert!((ratio(&rt) - 0.4).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn changed_topology_invalidates_only_its_group_and_does_not_reappear() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    let original = stored(&client);
    let mut doc = original.clone();
    doc.groups[0].state.tree =
        phux_client_core::layout::kill_pane(doc.groups[0].state.tree.as_ref().unwrap(), &id(2))
            .unwrap();
    install(&client, &doc, 2);
    poll(&mut rt);
    assert!((ratio(&rt) - 0.25).abs() < 1e-6);
    install(&client, &original, 3);
    poll(&mut rt);
    assert!(
        (ratio(&rt) - 0.25).abs() < 1e-6,
        "old witness cannot revive"
    );
    no_write(&client, &rt);
}

#[test]
fn a_reconnect_clears_committed_geometry() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    client.with_control(phux_client_runtime::control::ControlPlane::connection_opened);
    rt.update(|d, _| {
        d.refresh_layout(&client);
    });
    assert_eq!(
        rt.state.connection.layout,
        Some(LayoutNode::Leaf(id(1))),
        "no stale group while detached"
    );
}

#[test]
fn a_replacement_client_with_identical_ids_cannot_inherit_geometry() {
    let (old, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    let (replacement, _peer) = fixture(true);
    install(&replacement, &stored(&old), 2);
    rt.state.connection.client = Some(replacement.clone());
    rt.update(|d, _| {
        d.refresh_layout(&replacement);
    });
    assert!((ratio(&rt) - 0.25).abs() < 1e-6);
}

#[test]
fn canonical_edits_after_private_resize_cannot_leak_the_ratio() {
    let (client, mut rt) = fixture(true);
    let before = stored(&client);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    let (_, canonical) = rt.state.arrangement(&client).unwrap();
    assert_eq!(canonical.groups[0].state.tree, before.groups[0].state.tree);
    let tree = canonical.groups[0].state.tree.as_ref().unwrap();
    let closed = phux_client_core::layout::kill_pane(tree, &id(2))
        .unwrap()
        .unwrap();
    assert!((root_ratio(&closed) - 0.25).abs() < 1e-6);
    let split = phux_client_core::layout::split_at(tree, &id(1), &id(6), SplitDir::Horizontal, 0.5)
        .unwrap();
    assert!((root_ratio(&split) - 0.25).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn native_divider_keeps_its_bounds_and_rejects_nonfinite_input() {
    let (client, mut rt) = fixture(true);
    for (input, expected) in [(0.0, 0.1), (1.0, 0.9), (f32::NAN, 0.9)] {
        rt.update(|d, _| d.set_divider(&[], input));
        assert!((ratio(&rt) - expected).abs() < 1e-6);
    }
    no_write(&client, &rt);
}
