//! ADR-0035 `Asked` events: local attention, and peer asks with their question.

use super::*;

/// ADR-0035 `Asked` raises the (possibly unfocused) pane's attention and
/// dirties the chrome once; a repeat changes nothing; an unknown pane is
/// dropped without allocating a slot.
#[test]
fn asked_event_sets_attention_and_dirties_chrome_once() {
    let (left, right) = (tid(1), tid(2));
    let mut h = H::on(ws1(split2(1, 2, 1)), &[&left, &right]);
    assert!(h.send(event(&right, asked())).chrome_dirty);
    assert!(h.mirror.panes[&right].attention && !h.mirror.panes[&left].attention);
    assert!(!h.send(event(&right, asked())).chrome_dirty);
    assert!(h.mirror.panes[&right].attention);

    let unknown = tid(9);
    let mut h = H::on(ArrangementDoc::single(left.clone()), &[&left]);
    assert!(!h.send(event(&unknown, asked())).chrome_dirty);
    assert!(!h.mirror.panes.contains_key(&unknown));
}

/// A mirror slot does not make a peer's question local.
#[test]
fn peer_asked_event_with_a_cached_slot_routes_to_foreign_attention() {
    let peer = tid(9);
    let mut h = H::on(ArrangementDoc::single(tid(1)), &[&tid(1), &peer]);
    let outcome = h.send(event(&peer, asked()));
    assert_eq!(outcome.foreign_attention, Some(peer.clone()));
    assert_eq!(
        outcome.foreign_question.as_deref(),
        Some("deploy to prod?"),
        "the sidebar row says what it asks"
    );
    assert!(
        h.mirror.panes[&peer].attention,
        "retain until ownership is known"
    );
    assert!(!outcome.chrome_dirty);
}
