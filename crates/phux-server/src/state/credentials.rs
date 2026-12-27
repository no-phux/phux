//! Connection-bound, memory-only 1Password exchanges. No plaintext is retained here.

use super::ClientId;
use phux_protocol::credentials::{CredentialRequest, SecretValues};
use std::collections::HashMap;
use tokio::sync::oneshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Waiting,
    Ready,
    Claimed,
}

#[derive(Debug)]
struct Pending {
    requester: ClientId,
    provider: ClientId,
    request: CredentialRequest,
    phase: Phase,
    deadline: tokio::time::Instant,
    reply: oneshot::Sender<Option<SecretValues>>,
}

#[derive(Debug, Default)]
pub(crate) struct CredentialBroker {
    providers: HashMap<String, ClientId>,
    pending: HashMap<String, Pending>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> CredentialRequest {
        CredentialRequest {
            provider: "mac".into(),
            references: vec!["op://dev/item/token".into()],
            purpose: "agent".into(),
        }
    }

    #[test]
    fn one_connection_cannot_exhaust_provider_labels_and_disconnect_releases_its_slot() {
        let mut broker = CredentialBroker::default();
        broker.register("mac", ClientId(1)).unwrap();
        for suffix in 0..32 {
            assert!(
                broker
                    .register(&format!("alias-{suffix}"), ClientId(1))
                    .is_err()
            );
        }
        assert_eq!(broker.providers.len(), 1);
        // Polling the bound label remains idempotent.
        broker.register("mac", ClientId(1)).unwrap();
        for client in 2..=32 {
            broker
                .register(&format!("device-{client}"), ClientId(client))
                .unwrap();
        }
        assert!(broker.register("overflow", ClientId(33)).is_err());
        broker.register("mac", ClientId(1)).unwrap();
        broker.disconnect(ClientId(1));
        broker.register("replacement", ClientId(33)).unwrap();
        assert_eq!(broker.providers.len(), 32);
        assert_eq!(broker.provider("device-2"), Some(ClientId(2)));
    }

    #[tokio::test(start_paused = true)]
    async fn deadline_is_checked_before_settlement_even_without_a_timeout_task() {
        let mut broker = CredentialBroker::default();
        let mut reply = broker
            .insert(
                "id".into(),
                ClientId(3),
                ClientId(1),
                request(),
                std::time::Duration::from_secs(1),
            )
            .unwrap();
        assert!(broker.ready("id"));
        assert!(broker.claim(ClientId(1), "mac").is_some());
        tokio::time::advance(std::time::Duration::from_secs(1)).await;
        assert!(broker.completion_request("id", ClientId(1)).is_none());
        assert!(reply.try_recv().is_err());
        assert!(broker.pending.is_empty());
    }
}
