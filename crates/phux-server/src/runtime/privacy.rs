//! `PRIVACY_STATUS`: what [`about::privacy`] says, for the owner's socket.

use phux_protocol::policy::TransportType;
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use tracing::warn;

use crate::about;
use crate::state::{ClientId, ServerState, SharedState};

/// Answer `PRIVACY_STATUS` for `client_id`: refused off the Unix socket,
/// since which grants the host holds says what its panes can read.
pub(super) async fn handle(state: &SharedState, client_id: ClientId) -> CommandResult {
    if !state.with(|s| from_local_socket(s, client_id)) {
        warn!(?client_id, "PRIVACY_STATUS refused: local socket only");
        return CommandResult::error(
            ErrorCode::PermissionDenied,
            "PRIVACY_STATUS is accepted on the local socket only",
        );
    }
    match about::privacy::status().await {
        Ok(report) => CommandResult::OkWith(CommandValue::Json(report.to_string())),
        Err(message) => {
            warn!(%message, "PRIVACY_STATUS unavailable");
            CommandResult::error(ErrorCode::Unavailable, message)
        }
    }
}

fn from_local_socket(state: &ServerState, client_id: ClientId) -> bool {
    matches!(
        state
            .clients()
            .peer_identity(client_id)
            .map(|peer| peer.transport),
        Some(TransportType::UnixSocket)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::peer;

    #[test]
    fn only_the_unix_socket_may_ask() {
        let mut state = ServerState::new();
        let (local, quic, ws, unknown) = (ClientId(1), ClientId(2), ClientId(3), ClientId(4));
        state
            .clients_mut()
            .set_peer_identity(local, peer(TransportType::UnixSocket));
        state
            .clients_mut()
            .set_peer_identity(quic, peer(TransportType::Quic));
        state
            .clients_mut()
            .set_peer_identity(ws, peer(TransportType::WebSocket));
        assert!(from_local_socket(&state, local));
        for client in [quic, ws, unknown] {
            assert!(!from_local_socket(&state, client), "{client:?}");
        }
    }
}
