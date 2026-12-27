//! Ownership and canonical/edit admission through the desktop interface.

use super::*;

#[test]
fn canonical_native_tab_submission_after_resize_contains_only_shared_ratios() {
    let (client, mut rt) = fixture(false);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.4, true));
    no_write(&client, &rt);
    rt.state.write_tab(&client, &id(6)).expect("tab admitted");
    let writes: Vec<_> = outbound(&client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::ArrangementReplace { document, .. },
                ..
            } => Some(document),
            _ => None,
        })
        .collect();
    assert_eq!(writes.len(), 1, "the topology edit, not resize, publishes");
    let phux_protocol::wire::frame::ArrangementNode::Split { ratio, .. } = writes[0].groups[0].tree
    else {
        panic!("split")
    };
    assert!(
        (ratio - 0.25).abs() < 1e-6,
        "the actual wire command stays canonical"
    );
}
