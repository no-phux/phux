//! One `SHARE` round trip (`docs/share.md`).
//!
//! The server answers only while it advertises `SHARE`, which it does when
//! `[share] enabled` is true.

use std::path::Path;
use std::time::Duration;

use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::share::{MAX_SHARE_WAIT_SECS, ShareAnswer, ShareRequest};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use crate::attach::AttachError;
use crate::attach::connection::Connection;

/// Run `request` on the share `name`.
///
/// # Errors
///
/// Transport failures, a server that does not advertise `SHARE`, or a
/// command error. A typed share refusal is an [`Ok`] answer.
pub async fn share(
    socket: &Path,
    name: &str,
    request: ShareRequest,
) -> Result<ShareAnswer, AttachError> {
    let mut conn = Connection::connect(socket).await?;
    ensure_share(&conn)?;
    share_request(&mut conn, 1, name, request).await
}

/// Send one `SHARE` on a connection that is already open.
///
/// A transfer of several chunks uses this so it does not dial again.
///
/// # Errors
///
/// Transport failures, or a command error. A typed share refusal is an
/// [`Ok`] answer.
pub async fn share_request(
    conn: &mut Connection,
    request_id: u32,
    name: &str,
    request: ShareRequest,
) -> Result<ShareAnswer, AttachError> {
    if let ShareRequest::Changes { wait_secs, .. } = &request {
        let wait = Duration::from_secs((*wait_secs).min(MAX_SHARE_WAIT_SECS).saturating_add(5));
        conn.cover_reply_deadline(wait);
    }
    match conn
        .request(
            request_id,
            Command::Share {
                name: name.to_owned(),
                request,
            },
        )
        .await?
        .into_result_ignoring_interleaved()
    {
        CommandResult::OkWith(CommandValue::Json(text)) => serde_json::from_str(&text)
            .map_err(|error| AttachError::Protocol(format!("SHARE answer was not JSON: {error}"))),
        CommandResult::Error { code, message } => Err(AttachError::refusal(code, message)),
        other => Err(AttachError::Protocol(crate::explain::explain_unexpected(
            "SHARE", &other,
        ))),
    }
}

fn ensure_share(conn: &Connection) -> Result<(), AttachError> {
    if conn
        .server_features_ext2()
        .contains(ServerFeatureExt2::Share)
    {
        Ok(())
    } else {
        Err(AttachError::Refused(
            "this server does not answer SHARE; set [share] enabled = true".to_owned(),
        ))
    }
}
