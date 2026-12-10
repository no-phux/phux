//! `PRIVACY_STATUS` over a one-shot owner-socket connection: the macOS
//! privacy grants the server holds (`docs/install.md#macos-permissions`).

use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::wire::frame::Command;

use crate::attach::connection::Connection;
use crate::org::OrgError;

/// Ask the server on `socket` which privacy grants it holds.
///
/// # Errors
/// Connection failure, a server without `PRIVACY_STATUS`, a refusal, or a
/// non-JSON answer.
pub async fn privacy_status(socket: &std::path::Path) -> Result<serde_json::Value, OrgError> {
    let mut conn = Connection::connect(socket)
        .await
        .map_err(OrgError::Attach)?;
    crate::org::request_json(
        &mut conn,
        ServerFeatureExt::PrivacyStatus,
        Command::PrivacyStatus,
        "PRIVACY_STATUS answered without JSON",
    )
    .await
}
