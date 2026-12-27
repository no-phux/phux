//! `OPEN_LISTENER` of protocol 1.x: a door for one attach
//! ([`one_attach`](super::listeners::one_attach)).

use phux_protocol::policy::TransportType;
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode, ListenerTransport};
use tokio_util::sync::CancellationToken;
use tracing::warn;

use super::listeners::one::One;
use super::listeners::one_attach::{self, NoDoor};
use crate::runtime::apps::InputLane;
use crate::state::{ClientId, SharedState};

/// Open a QUIC listener for one remote attach and report how to reach it.
///
/// **Local only**, for the reason `SHUTDOWN` is: the command widens who can
/// reach the server, so only a peer the kernel has already authenticated as
/// the serving user may ask for it. A paired phone cannot open more doors.
pub(super) fn handle_open_listener(
    state: &SharedState,
    client_id: ClientId,
    transport: ListenerTransport,
    (port_range, linger_secs): (Option<(u16, u16)>, u32),
    input_lane: Option<&InputLane>,
    root_token: &CancellationToken,
) -> CommandResult {
    if let Some(refused) = door_refusal(state, client_id) {
        return refused;
    }
    if transport != ListenerTransport::Quic {
        let transport = transport.to_u8();
        return CommandResult::error(
            ErrorCode::InvalidCommand,
            format!("OPEN_LISTENER: transport {transport} is not defined; only QUIC (0) is"),
        );
    }
    let home = One {
        state: state.clone(),
        root_token: root_token.child_token(),
        input_lane: input_lane.cloned(),
    };
    match one_attach::open(home, port_range, linger_secs) {
        Ok(door) => {
            let document = serde_json::json!({
                "schema_version": 1,
                "transport": "quic",
                "port": door.port,
                "cert_fingerprint": door.cert_fingerprint,
                "token": door.token,
                "credential_id": door.credential_id,
                "linger_secs": door.linger_secs,
            });
            CommandResult::OkWith(CommandValue::Json(document.to_string()))
        }
        Err(why) => {
            let code = match why {
                NoDoor::WrongPorts { .. } => ErrorCode::InvalidCommand,
                NoDoor::NoPort { .. } => ErrorCode::ResourceExhausted,
                NoDoor::Failed(_) => ErrorCode::InternalError,
            };
            CommandResult::error(code, format!("OPEN_LISTENER: {why}"))
        }
    }
}

/// Why this door may not open, if it may not: only the owner's socket asks,
/// and never under `[policy] mode = "local"`, which admits no remote door
/// (`docs/remote.md#who-can-connect`).
fn door_refusal(state: &SharedState, client_id: ClientId) -> Option<CommandResult> {
    if !from_local_socket(state, client_id) {
        warn!(?client_id, "OPEN_LISTENER refused: local socket only");
        return Some(CommandResult::error(
            ErrorCode::PermissionDenied,
            "OPEN_LISTENER is accepted on the local socket only".to_owned(),
        ));
    }
    if state.with(|s| s.config().policy_posture).is_local() {
        warn!(?client_id, "OPEN_LISTENER refused: [policy] mode is local");
        return Some(CommandResult::error(
            ErrorCode::PermissionDenied,
            "OPEN_LISTENER is unavailable under [policy] mode = \"local\"".to_owned(),
        ));
    }
    None
}

/// Whether `client_id` reached the server over its Unix socket.
fn from_local_socket(state: &SharedState, client_id: ClientId) -> bool {
    let transport = state.with(|s| {
        s.clients()
            .peer_identity(client_id)
            .map(|peer| peer.transport)
    });
    matches!(transport, Some(TransportType::UnixSocket))
}
