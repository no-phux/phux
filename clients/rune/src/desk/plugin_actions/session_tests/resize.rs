//! Captured portable resize commits to the ordinary native private geometry.
use super::fixture::{Package, id, invoke, until, window};
use phux_client_core::layout::LayoutNode;
use phux_plugin::wire::{Effect, ResizeDirection};
use phux_protocol::wire::frame::{Command, FrameKind};

fn root(tree: &LayoutNode) -> f32 {
    match tree {
        LayoutNode::Split { ratio, .. } => *ratio,
        LayoutNode::Leaf(_) => panic!("split"),
    }
}

#[test]
fn native_portable_resize_is_immediate_private_and_never_a_layout_receipt() {
    let package = Package::new(vec![
        Effect::FocusPane { pane: "@2".into() },
        Effect::ResizePane {
            direction: ResizeDirection::Right,
            amount: 10,
        },
        Effect::ResizePane {
            direction: ResizeDirection::Right,
            amount: 10,
        },
    ]);
    let (client, mut rt) = window();
    let (watcher, mut other) = window();
    package.install(&mut rt);
    let _ = crate::wire_fixture::outbound(&client);
    invoke(&mut rt);
    until(&mut rt, |d| d.plugins.dialogue.is_some());
    until(&mut rt, super::done);
    assert_eq!(rt.state.shown_resource(), Some(&id(2)));
    let replies = package.replies();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[1]["result"]["value"]["kind"], "resized");
    assert_eq!(replies[2]["result"]["value"]["kind"], "resized");
    assert!((root(rt.state.connection.layout.as_ref().unwrap()) - 0.7).abs() < 1e-6);
    assert!((root(other.state.connection.layout.as_ref().unwrap()) - 0.5).abs() < 1e-6);
    for (client, rt) in [(&client, &mut rt), (&watcher, &mut other)] {
        let (_, canonical) = rt.state.arrangement(client).unwrap();
        assert!(
            (root(canonical.groups[0].state.tree.as_ref().unwrap()) - 0.5).abs() < 1e-6,
            "topology writers must never borrow private ratios"
        );
        assert!(rt.state.connection.layout_ops.is_empty());
        assert!(
            !crate::wire_fixture::outbound(client)
                .iter()
                .any(|frame| matches!(
                    frame,
                    FrameKind::Command {
                        command: Command::ArrangementReplace { .. },
                        ..
                    }
                )),
            "local resize queues no arrangement command"
        );
    }
}
