//! Native divider commits are private to a Desk, not optimistic server writes.

use super::fixture::{fixture, outbound, stored};
use super::*;
use phux_client_core::layout::ArrangementDoc;
use phux_client_runtime::Client;
use phux_protocol::wire::frame::{Command, FrameKind};

mod continuity;
mod geometry;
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
fn a_reconnect_clears_committed_geometry_and_held_preview() {
    let (client, mut rt) = fixture(false);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.4, true));
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.6, false));
    client.with_control(phux_client_runtime::control::ControlPlane::connection_opened);
    rt.update(|d, _| {
        d.refresh_layout(&client);
    });
    assert_eq!(
        rt.state.connection.layout,
        Some(LayoutNode::Leaf(id(1))),
        "no stale group while detached"
    );
    assert!(!rt.state.connection.divider.dragging());
}

#[test]
fn canonical_edits_after_private_resize_cannot_leak_the_ratio() {
    let (client, mut rt) = fixture(false);
    let before = stored(&client);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.4, true));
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
