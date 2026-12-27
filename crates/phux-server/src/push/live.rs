//! A closed phone's Lock Screen card
//! ([Live Activity](../../../../docs/protocol-files.md#live-activity)).
//!
//! A phone registers `phux.live/v1/<device>` like a push grant. While the
//! connection that wrote it is gone, the server posts how many agents wait
//! on the person and how many work whenever either count moves; the gateway
//! turns that into an `ActivityKit` push. Counts only: no pane, session or
//! question leaves the host.

use super::GrantValue;

/// Agents waiting on the person (blocked, or an action held for approval)
/// and agents working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) waiting: usize,
    pub(crate) working: usize,
}

pub(crate) async fn post(target: &GrantValue, counts: Counts) -> Result<u16, String> {
    let body = serde_json::json!({
        "schema_version": 1,
        "host": target.host,
        "waiting": counts.waiting,
        "working": counts.working,
    });
    super::post_json(target, &body).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ClientId;
    use phux_protocol::wire::frame::Scope;

    #[test]
    fn an_away_phone_hears_each_change_once_and_a_present_one_nothing() {
        let mut s = ServerState::new();
        let key = format!("{LIVE_GRANT_KEY_PREFIX}phone-1");
        s.metadata_set(
            &Scope::Global,
            &key,
            br#"{"gateway":"https://live.example/live","grant":"0123456789abcdef","host":"mini"}"#
                .to_vec(),
        );
        assert!(s.push_grants_mut().register(&key, ClientId(7)));
        s.set_client_connection_cancellation(ClientId(7), CancellationToken::new());
        assert!(
            due(&mut s).is_empty(),
            "a connected phone keeps its own card"
        );

        s.forget_connection(ClientId(7));
        let quiet = Counts {
            waiting: 0,
            working: 0,
        };
        let sent: Vec<_> = due(&mut s).into_iter().map(|(g, c)| (g.host, c)).collect();
        assert_eq!(
            sent,
            [("mini".to_owned(), quiet)],
            "the first tick away syncs the card"
        );
        assert!(due(&mut s).is_empty(), "nothing moved");

        let pane = Scope::Resource(phux_protocol::ids::ResourceId::local(3));
        let record = br#"{"name":"rev","kind":"claude","state":"blocked"}"#.to_vec();
        s.metadata_set(&pane, RESOURCE_AGENT_KEY, record);
        let waits = Counts {
            waiting: 1,
            working: 0,
        };
        let sent: Vec<_> = due(&mut s).into_iter().map(|(_, c)| c).collect();
        assert_eq!(sent, [waits], "an agent that blocks moves the card");
    }
}
