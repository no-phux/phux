//! Attaching to a session with nothing to show, and what a layout read then
//! may bring.

use super::*;

/// Attaching to an already-empty session starts in the empty state (no slot
/// for the sentinel focus), and a persisted layout of only dead panes is
/// discarded rather than attached.
#[test]
fn attaching_to_an_empty_session_starts_and_stays_empty() {
    let sid = SessionId::new(4);
    let snapshot = SessionSnapshot::new(sid, WindowId::new(0), ResourceId::local(0))
        .with_sessions(vec![SessionInfo::new(sid, "parked").with_keep_empty(true)]);
    let mut h = H::on(ArrangementDoc::single(tid(9)), &[]);
    let outcome = h.send(attached(snapshot, 3));
    assert_eq!(
        h.mirror.lifetime,
        phux_protocol::wire::frame::SessionLifetime::Persistent,
        "a legacy keep-empty facet reads as persistent"
    );
    assert_eq!(h.mirror.session_name, "parked");
    assert!(h.mirror.workspace.groups.is_empty());
    assert_eq!(h.mirror.focused_resource, None);
    assert!(
        h.mirror.panes.is_empty(),
        "the sentinel focus must not get a slot"
    );
    assert!(outcome.subscribe_layout);
    assert_eq!(outcome.own_client_id, Some(ClientId::new(3)));

    // Only another host's pane can be dead: a local one was read off a live
    // record, so it is newer than the snapshot, and shown.
    let outcome = h.adopt_read(ArrangementDoc::single(edge_pane()));
    assert!(outcome.layout_get_answered && outcome.layout_discarded);
    assert!(outcome.attach_panes.is_empty(), "no dead pane is attached");
    assert!(h.mirror.workspace.groups.is_empty());
    assert_eq!(h.mirror.focused_resource, None);

    let outcome = h.adopt_read(ArrangementDoc::single(tid(9)));
    assert!(!outcome.layout_discarded);
    assert_eq!(outcome.attach_panes, [tid(9)]);
}
