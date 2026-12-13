//! Per-pane metadata pushes: whose record lands where.

use super::*;

/// A `phux.agent/v1` push for a pane outside our workspace is a peer's, even
/// with a mirror slot; folding it locally would be evicted on the next sweep.
#[test]
fn a_foreign_agent_record_push_stays_out_of_the_local_index() {
    use phux_protocol::wire::frame::RESOURCE_AGENT_KEY;
    let mut h = H::on(ArrangementDoc::single(tid(1)), &[&tid(1), &tid(77)]);
    let record = br#"{"name":"claude","kind":"claude","state":"blocked"}"#.to_vec();
    let outcome = h.send(meta_changed(
        Scope::Resource(tid(77)),
        RESOURCE_AGENT_KEY,
        Some(record),
    ));
    assert!(!outcome.agent_meta_changed);
    assert_eq!(
        outcome.foreign_agent.as_ref().map(|(id, _)| id.clone()),
        Some(tid(77))
    );
}

/// A `phux.sized-by/v1` record naming another client puts a note on the
/// pane's letterbox and repaints it; one naming this client clears it.
#[test]
fn a_sized_by_record_from_another_client_notes_the_letterbox() {
    use phux_protocol::wire::frame::RESOURCE_SIZED_BY_KEY;
    let mut h = H::on(ArrangementDoc::single(tid(1)), &[&tid(1)]);
    h.mirror.agent_meta.own_client = Some(ClientId::new(3));
    let mut sized = |record: Option<&[u8]>| {
        h.send(meta_changed(
            Scope::Resource(tid(1)),
            RESOURCE_SIZED_BY_KEY,
            record.map(<[u8]>::to_vec),
        ))
        .panes_dirty
    };
    let phone = br#"{"client":9,"client_name":"phux-rune/1.0","platform":"ios"}"#;
    assert!(sized(Some(phone)), "another client sized it");
    assert!(!sized(Some(phone)), "an unchanged note repaints nothing");
    assert!(sized(Some(br#"{"client":3}"#)), "this client took it back");
    assert!(!sized(None), "no note either way");
}
