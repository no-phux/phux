//! Deterministic candidate/commit handoff across a real runtime reconnect.
use super::*;
use crate::wire_fixture::{answer, attach_id, attached, hello, organization_request};
use phux_protocol::{
    ids::{Revision, SessionId, WindowId},
    wire::{
        frame::{CommandValue, OrganizationPage},
        info::{ResourceInfo, SessionInfo, SessionSnapshot},
    },
};

fn reconnect(client: &Client, doc: &ArrangementDoc) {
    let org = client.organization();
    let session = org.sessions()[0].key;
    client.with_control(phux_client_runtime::control::ControlPlane::connection_opened);
    outbound(client);
    client.feed(hello(1, true)).unwrap();
    let sent = outbound(client);
    let request = organization_request(&sent).expect("new epoch organization seed");
    let page = OrganizationPage::new(org.authority().unwrap(), Revision::new(2), 0)
        .with_sessions(org.sessions().to_vec())
        .with_resources(org.resources().to_vec());
    answer(
        client,
        request,
        CommandValue::OrganizationPage(Box::new(page)),
    );
    install(client, doc, 2);
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), id(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work").with_key(Some(session)),
        ])
        .with_resources(
            org.resources()
                .iter()
                .map(|record| {
                    ResourceInfo::new(record.live.clone().unwrap(), WindowId::new(1), 80, 24)
                        .with_kind(record.kind)
                        .with_session(Some(SessionId::new(1)))
                })
                .collect(),
        );
    let attach = attach_id(&sent).expect("new epoch attach");
    attached(client, attach, snapshot);
    for record in org
        .resources()
        .iter()
        .filter(|record| record.kind == phux_protocol::ResourceKind::Terminal)
    {
        let terminal = record.live.as_ref().unwrap();
        let stream = u64::from(terminal.local_id().unwrap());
        crate::wire_fixture::bootstrap(client, terminal, [stream, 2], [80, 24], b"new epoch");
    }
    client
        .feed(FrameKind::AttachReady { attach_id: attach })
        .unwrap();
    assert_eq!(
        client.status(),
        phux_client_runtime::control::Status::Attached
    );
}

#[test]
fn a_candidate_from_the_old_epoch_cannot_restore_old_ratios_after_hello() {
    let (client, mut rt) = fixture(false);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.4, true));
    let (_, projected) = rt.state.effective_arrangement(&client).unwrap();
    let group = &projected.groups[0];
    let candidate =
        crate::desk::layout::with_ratio(group.state.tree.as_ref().unwrap(), &[false], 0.65)
            .unwrap();
    let epoch = client.connection_epoch();
    // The preparer already handed off its tree. Complete HELLO/attach on the
    // SAME runtime with identical IDs before record's first arrangement read.
    reconnect(&client, &stored(&client));
    assert!(client.connection_epoch() > epoch);
    assert!(
        rt.state
            .record_client_geometry(&client, group.id, &candidate)
            .is_err()
    );
    let current = rt.state.effective_arrangement(&client).unwrap().1;
    let tree = current.groups[0].state.tree.as_ref().unwrap();
    assert!(
        (root_ratio(tree) - 0.25).abs() < 1e-6,
        "old root override stays retired"
    );
    let LayoutNode::Split { left, .. } = tree else {
        panic!("split")
    };
    assert!(
        (root_ratio(left) - 0.5).abs() < 1e-6,
        "old candidate's nested edit is refused too"
    );
    no_write(&client, &rt);
}
