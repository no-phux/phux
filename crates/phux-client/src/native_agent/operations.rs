//! Typed native launch, exact command ingress, and stored launch recipe reads.

#[cfg(test)]
mod tests;

use std::path::Path;

use phux_protocol::native_agent::{
    NativeRequest, NativeRequestPayload, SpawnNativeAgent, SpawnedNativeAgent,
};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use super::ClientError;
use crate::attach::connection::Connection;

/// Spawn a native agent once; transport loss never triggers a second launch.
///
/// # Errors
/// Returns local validation, transport, broker refusal, or malformed reply errors.
/// Delivery may be unknown on transport loss: do not use the controller-only
/// `ClientError::is_retryable` classification to replay a spawn.
pub async fn spawn(
    socket: &Path,
    spec: SpawnNativeAgent,
) -> Result<SpawnedNativeAgent, ClientError> {
    let request =
        NativeRequestPayload::new(NativeRequest::Spawn { spec }).map_err(ClientError::Invalid)?;
    let mut connection = Connection::connect(socket)
        .await
        .map_err(ClientError::Transport)?;
    // Connection::request checks NativeAgent negotiation before sending the tag.
    let (result, _) = connection
        .request(1, Command::NativeAgent { request })
        .await
        .map_err(ClientError::Transport)?
        .into_parts();
    drop(connection);
    match result {
        CommandResult::OkWith(CommandValue::Json(value)) => serde_json::from_str(&value)
            .map_err(|error| ClientError::Protocol(format!("invalid native spawn reply: {error}"))),
        CommandResult::Error { code, message } => Err(ClientError::Refused { code, message }),
        _ => Err(ClientError::Protocol(
            "server returned no native spawn transaction result".to_owned(),
        )),
    }
}
