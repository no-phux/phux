//! The audit log of viewers' document input (`SEND_DOCUMENT_INPUT`). Text is
//! never logged, only its length. Typing is grouped into bursts (one sender,
//! resource, and outcome until [`QUIET`]): the first intent is logged at
//! once, a summary of the rest when the burst ends.

#[cfg(test)]
mod tests {
    use super::*;

    fn key(outcome: &str) -> Key {
        Key {
            who: "owner".into(),
            resource: "@3".into(),
            outcome: outcome.into(),
        }
    }

    #[test]
    fn typing_is_one_line_then_one_summary() {
        let mut bursts = Bursts(None);
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        assert!(bursts.note(&key("relayed"), "type", 1, at(0)));
        assert!(!bursts.note(&key("relayed"), "type", 5, at(300)));
        assert!(!bursts.note(&key("relayed"), "key", 0, at(600)));
        // Another outcome is its own burst.
        assert!(bursts.note(&key("refused"), "click", 0, at(700)));
        // Not quiet yet.
        assert_eq!(bursts.settle(&key("relayed"), Some(at(2000))), None);
        let ended = bursts.settle(&key("relayed"), Some(at(2600))).unwrap();
        assert_eq!((ended.more, ended.chars), (2, 5));
        assert_eq!(ended.kinds, BTreeMap::from([("key", 1), ("type", 1)]));
        // The next intent opens a fresh burst.
        assert!(bursts.note(&key("relayed"), "type", 3, at(2700)));
        assert!(bursts.settle(&key("refused"), None).is_some());
    }

    /// A hub's claim of who it relays for names the sender only from a
    /// link that may vouch for it; anything else keeps the link's own name.
    #[test]
    fn a_relay_claim_is_believed_only_from_a_full_control_link() {
        use crate::policy::ConnectionGrant;
        use phux_protocol::policy::{PeerIdentity, TransportType};
        use phux_protocol::scope::TerminalScopeSet;
        let scoped = |scopes: &[&str]| {
            let set = TerminalScopeSet::parse_all(scopes).unwrap();
            ConnectionGrant::scoped(set, Some("sha256:link".to_owned())).unwrap()
        };
        let mut state = ServerState::new();
        let (hub, bot, owner) = (ClientId(1), ClientId(2), ClientId(3));
        state.set_connection_grant(hub, scoped(&[crate::workload::PAIRED_DEVICE_SCOPE]));
        state.set_connection_grant(bot, scoped(&["input@display"]));
        state.set_connection_grant(owner, ConnectionGrant::owner());
        state.clients_mut().set_peer_identity(
            owner,
            PeerIdentity {
                uid: 0,
                ..crate::test_support::peer(TransportType::UnixSocket)
            },
        );
        state.set_client_name(owner, "Rune".to_owned());
        let claim = OnBehalfOf {
            credential: "sha256:phone".to_owned(),
            name: "iPhone".to_owned(),
        };
        let claim = Some(&claim);

        assert_eq!(origin(&state, hub, claim), "iPhone");
        assert_eq!(
            who(&state, hub, claim),
            r#"via hub anonymous, on behalf of sha256:phone ("iPhone")"#
        );
        assert_eq!(
            origin(&state, owner, claim),
            "iPhone",
            "an ssh or uplink hub"
        );
        // A person's device paired before scope schema v2, with the legacy
        // six-verb ceiling plus its watch grants, is believed; the same
        // ceiling on an automation key, or one verb short, is not.
        let legacy = [
            crate::workload::LEGACY_PAIRED_DEVICE_SCOPE,
            "observe@display",
            "observe@window",
            "input@display",
            "input@window",
        ];
        let (old_hub, old_bot, short) = (ClientId(4), ClientId(5), ClientId(6));
        state.set_connection_grant(
            old_hub,
            scoped(&legacy).with_kind(phux_core::actor::PrincipalKind::Human),
        );
        state.set_connection_grant(old_bot, scoped(&legacy));
        state.set_connection_grant(
            short,
            scoped(&["inventory,observe,create,bind,input@global"])
                .with_kind(phux_core::actor::PrincipalKind::Human),
        );
        assert_eq!(origin(&state, old_hub, claim), "iPhone");
        assert_eq!(origin(&state, old_bot, claim), "client:5");
        assert_eq!(origin(&state, short, claim), "client:6");
        // An automation key's claim is ignored.
        assert_eq!(origin(&state, bot, claim), "client:2");
        assert_eq!(who(&state, bot, claim), "anonymous");
        // No claim: the connection itself.
        assert_eq!(who(&state, owner, None), "owner");

        // What a hub stamps: its caller's credential and name, cut short.
        let stamp = state.relayed_for(owner);
        assert_eq!(
            (stamp.credential.as_str(), stamp.name.as_str()),
            ("owner", "Rune")
        );
        state.set_client_name(owner, "é".repeat(200));
        assert_eq!(state.relayed_for(owner).name.len(), 254);
    }
}
