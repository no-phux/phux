//! The one place a wire resource id becomes something actionable:
//! [`ServerState::resolve_resource`] classifies it as local, relayed to a
//! satellite (with the rewritten id and link, if a hub), or unknown. It
//! does not act; callers forward or refuse. `Local` yields the
//! kind-agnostic [`ResourceHandle`].

#[cfg(test)]
mod tests {
    use phux_protocol::ids::{ResourceId as WireResourceId, SatelliteHost};
    use tokio_util::sync::CancellationToken;

    use super::{Resolved, ServerState};
    use crate::hub::relay::{HubRelays, RelayHandle};
    use crate::state::tests::mk_handle;

    /// Local, satellite with and without a link, and unknown ids.
    #[test]
    fn resolve_resource_separates_local_relayed_and_unknown() {
        let mut server = ServerState::new();
        let (_session, pane) = server.seed_session("default");
        let wire = server
            .register_resource_handle(pane, mk_handle(), CancellationToken::new())
            .unwrap();

        match server.resolve_resource(&wire) {
            Resolved::Local(local) => {
                assert_eq!(
                    local.id, pane,
                    "the seam yields the core id, not the wire id"
                );
                assert_eq!(local.handle.kind, crate::resource::ResourceKind::Terminal);
            }
            other => panic!("a registered local resource must resolve Local, got {other:?}"),
        }

        assert!(
            matches!(
                server.resolve_resource(&WireResourceId::local(9_999)),
                Resolved::Unknown
            ),
            "a Local-tagged id this server never minted is Unknown",
        );

        let host = SatelliteHost::from("edge");
        let satellite_id = WireResourceId::satellite(host.clone(), 7);
        match server.resolve_resource(&satellite_id) {
            Resolved::Remote(route) => {
                assert_eq!(route.host, host);
                assert_eq!(route.id, 7);
                assert_eq!(
                    route.local_wire_id(),
                    WireResourceId::local(7),
                    "the relayed frame carries the satellite's own Local id",
                );
                assert!(
                    route.relay.is_none(),
                    "a server that is not a hub for the host has no link to forward on",
                );
            }
            other => panic!("a Satellite-tagged id must resolve Remote, got {other:?}"),
        }

        let relays = HubRelays::default();
        let (relay, _mailbox) = RelayHandle::new(host);
        relays.insert(relay);
        server.federation_mut().set_relays(relays);
        match server.resolve_resource(&satellite_id) {
            Resolved::Remote(route) => assert!(
                route.relay.is_some(),
                "once the hub dials the host, the route carries its link",
            ),
            other => panic!("a Satellite-tagged id must resolve Remote, got {other:?}"),
        }
    }
}
