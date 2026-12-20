//! `MIRROR` and `MIRROR_PROVIDE`: a host's capture targets and its
//! on-demand mirrors (`docs/resource-kinds.md#standing-mirrors`).

use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::wire::frame::{Command, MirrorOp};

use crate::attach::connection::Connection;
use crate::org::OrgError;

/// Send one `MIRROR` and read its JSON answer.
///
/// # Errors
/// A server without `MIRRORS`, the transport, a refusal, or a non-JSON
/// answer.
pub async fn mirror(
    conn: &mut Connection,
    host: Option<String>,
    op: MirrorOp,
) -> Result<serde_json::Value, OrgError> {
    send(conn, Command::Mirror { host, op }).await
}

/// Report this host's capture targets (a JSON array) over an existing owner
/// connection `conn`; the answer names the mirrors to run.
///
/// # Errors
/// A server without `MIRRORS`, the transport, a refusal, or a non-JSON
/// answer.
pub async fn provide_on(
    conn: &mut Connection,
    targets: String,
) -> Result<serde_json::Value, OrgError> {
    send(conn, Command::MirrorProvide { targets }).await
}

/// Report this host's capture targets (a JSON array) as Rune's macOS
/// runner, over the owner socket at `socket`; the answer names the mirrors
/// to run.
///
/// # Errors
/// Connect failures, or any [`provide_on`] error.
pub async fn provide(
    socket: &std::path::Path,
    targets: String,
) -> Result<serde_json::Value, OrgError> {
    let mut conn = Connection::connect(socket)
        .await
        .map_err(OrgError::Attach)?;
    provide_on(&mut conn, targets).await
}

async fn send(conn: &mut Connection, command: Command) -> Result<serde_json::Value, OrgError> {
    crate::org::request_json(
        conn,
        ServerFeatureExt::Mirrors,
        command,
        "MIRROR answered without JSON",
    )
    .await
}
