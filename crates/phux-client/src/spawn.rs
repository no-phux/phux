//! Unplaced `SPAWN_RESOURCE` and canonical placed spawn for CLI and MCP.

use std::path::Path;

use phux_protocol::ids::{IdempotencyKey, ResourceId, SessionId};
use phux_protocol::wire::UnreadableResult;
use phux_protocol::wire::frame::{
    ErrorCode, FrameKind, RESOURCE_PARENT_KEY, Scope, SpawnError, SpawnResult,
};
use phux_protocol::wire::info::SessionSnapshot;

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::state::Degradation;

mod placed;
pub use placed::{PlacedSpawn, PlacedSpawnError};

/// Send a `SPAWN_RESOURCE` frame over `conn` and return the matching
/// `RESOURCE_SPAWNED` result with any interleaved notices.
///
/// A correlated `ERROR` (a satellite may answer a relayed spawn that way) is
/// folded into [`SpawnResult::Err`]: a refusal into `SpawnFailed`, but a code
/// this build does not know (`UNREADABLE_REPLY` included) into
/// [`SpawnError::Unknown`], since the pane may exist.
pub async fn spawn(
    conn: &mut Connection,
    frame: &FrameKind,
) -> Result<(SpawnResult, Degradation), AttachError> {
    let (answer, interleaved) = conn.request_spawn(frame).await?.into_parts();
    let degradation = Degradation::from_interleaved(&interleaved);
    let result = answer.unwrap_or_else(|refusal| {
        if matches!(refusal.code, ErrorCode::Unknown(_)) {
            // Only matched on, never encoded: no wire bytes to carry.
            return SpawnResult::Err(SpawnError::Unknown(UnreadableResult::from_wire(Vec::new())));
        }
        SpawnResult::Err(SpawnError::SpawnFailed(format!(
            "server refused the spawn: {refusal}"
        )))
    });
    Ok((result, degradation))
}

/// [`spawn`] over a fresh connection.
pub async fn spawn_on(
    socket_path: &Path,
    frame: &FrameKind,
) -> Result<(SpawnResult, Degradation), AttachError> {
    let mut conn = Connection::connect(socket_path).await?;
    let outcome = spawn(&mut conn, frame).await?;
    drop(conn);
    Ok(outcome)
}

/// The environment variable the server injects into every pane: that pane's
/// local wire id, written as bare digits (`5`) so shell hooks can prefix `@`
/// themselves.
pub const TERMINAL_ID_ENV: &str = "PHUX_TERMINAL_ID";

/// Parse a `PHUX_TERMINAL_ID` value: bare digits (`5`) or the `@5` spelling
/// older guardians wrote, never the reserved id `0`.
#[must_use]
pub fn parse_terminal_id(raw: &str) -> Option<u32> {
    let digits = raw.strip_prefix('@').unwrap_or(raw);
    digits.parse::<u32>().ok().filter(|id| *id != 0)
}

/// The pane this process runs in, from [`TERMINAL_ID_ENV`]; `None` outside a
/// pane.
#[must_use]
pub fn own_terminal_id() -> Option<u32> {
    parse_terminal_id(&std::env::var(TERMINAL_ID_ENV).ok()?)
}

/// [`own_terminal_id`], when that pane is on the server at `socket`: a pane
/// id means nothing on another server, so one that `PHUX_SOCKET` says this
/// process does not run on is `None`.
#[must_use]
pub fn own_terminal_id_on(socket: &Path) -> Option<u32> {
    let raw = std::env::var(TERMINAL_ID_ENV).ok();
    let env_socket = std::env::var_os("PHUX_SOCKET");
    own_terminal_id_for(raw.as_deref(), env_socket.as_deref().map(Path::new), socket)
}

fn own_terminal_id_for(
    raw_terminal_id: Option<&str>,
    env_socket: Option<&Path>,
    socket: &Path,
) -> Option<u32> {
    let id = parse_terminal_id(raw_terminal_id?)?;
    let same = env_socket
        .filter(|own| !own.as_os_str().is_empty())
        .is_none_or(|own| same_socket(own, socket));
    same.then_some(id)
}

/// Whether two socket paths name one socket (`/tmp` is a link on macOS).
fn same_socket(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Local pane `id` as a spawn's `owner_terminal`, or `None` when it is gone.
///
/// The new pane joins the owner's session and starts in its directory. A
/// program can outlive its pane, and a spawn naming a gone one is refused.
///
/// # Errors
///
/// Transport failures, or the server's refusal of `GET_STATE`.
pub async fn owner_pane(socket_path: &Path, id: u32) -> Result<Option<ResourceId>, AttachError> {
    let view = crate::state::get_state(socket_path).await?;
    // A partial view is fine: the pane named is local.
    let snapshot = view.into_snapshot_ignoring_degradation();
    let owner = ResourceId::local(id);
    Ok((snapshot.resources.iter())
        .any(|info| info.id == owner)
        .then_some(owner))
}

/// Record local pane `parent` as the `phux.parent/v1` of the pane `child`
/// just spawned, and confirm it with a read-back: `SET_METADATA` has no
/// reply. `Ok(false)` when the server refused or kept another value.
pub async fn record_parent(
    socket_path: &Path,
    child: &ResourceId,
    parent: u32,
) -> Result<bool, AttachError> {
    let scope = Scope::Resource(child.clone());
    let value = parent.to_string().into_bytes();
    let mut conn = Connection::connect(socket_path).await?;
    let (answer, _) = conn
        .set_metadata_confirmed(1, scope, RESOURCE_PARENT_KEY, value.clone())
        .await?
        .into_parts();
    Ok(answer.is_ok_and(|held| held == Some(value)))
}

/// Why a string is not an idempotency key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("an idempotency key is 32 hex digits (16 bytes), not all zero")]
pub struct InvalidIdempotencyKey;

/// Parse an idempotency key (ADR-0126): 32 hex digits, not all zero. Draw
/// one from a CSPRNG per logical operation and reuse it on every retry.
///
/// # Errors
///
/// [`InvalidIdempotencyKey`] for any other text.
pub fn parse_idempotency_key(text: &str) -> Result<IdempotencyKey, InvalidIdempotencyKey> {
    if text.len() != 32 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(InvalidIdempotencyKey);
    }
    let mut bytes = [0_u8; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        let at = index * 2;
        *byte = u8::from_str_radix(&text[at..at + 2], 16).map_err(|_| InvalidIdempotencyKey)?;
    }
    IdempotencyKey::new(bytes).ok_or(InvalidIdempotencyKey)
}

/// The `phux spawn --json` result document, which the MCP `phux_spawn` tool
/// also returns.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct SpawnedDocument<'a> {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The new pane's id: satellite-local when `satellite` is set (address it
    /// through the hub as `satellite` + `terminal_id`).
    pub terminal_id: u32,
    /// The satellite host the pane runs on; null for this server.
    pub satellite: Option<&'a str>,
    /// Whether a keyed retry answered an earlier spawn's pane.
    pub replayed: bool,
}

/// The [`SpawnedDocument`] for `terminal_id`. One builder for the CLI and
/// the MCP `phux_spawn` tool.
#[must_use]
pub fn spawned_document(terminal_id: &ResourceId, replayed: bool) -> serde_json::Value {
    let (terminal_id, satellite) = match terminal_id {
        ResourceId::Local { id } => (*id, None),
        ResourceId::Satellite { host, id } => (*id, Some(host.as_str())),
    };
    serde_json::json!(SpawnedDocument {
        schema_version: crate::agent::document::V1,
        terminal_id,
        satellite,
        replayed,
    })
}

/// What a spawn whose outcome is unknown reports: never "refused" or
/// "failed", since a retry could duplicate the pane.
pub const SPAWN_OUTCOME_UNKNOWN: &str = "spawn outcome unknown: the server answered, but this \
     build could not read whether it created the pane; it may exist, so check `phux ls` \
     before retrying";

/// Whether `err` leaves the spawn's outcome unknown rather than refused.
#[must_use]
pub const fn spawn_outcome_unknown(err: &SpawnError) -> bool {
    matches!(err, SpawnError::Unknown(_))
}

/// The actionable sentence for a typed `SpawnError`, shared by `phux spawn`,
/// `phux launch`, and the MCP `phux_spawn` tool.
#[must_use]
pub fn spawn_error_message(err: &SpawnError) -> String {
    match err {
        SpawnError::GroupNotFound => "spawn failed: server rejected the default group".to_owned(),
        SpawnError::SpawnFailed(reason) => format!("spawn failed: {reason}"),
        SpawnError::UnsupportedSatelliteRoute => "spawn failed: no route to that satellite \
             (is the server running with --hub, and the name in \
             `phux host ls --role satellite`?)"
            .to_owned(),
        SpawnError::SatelliteUnreachable(reason) => {
            format!("spawn failed: satellite unreachable: {reason}")
        }
        SpawnError::Unknown(_) => SPAWN_OUTCOME_UNKNOWN.to_owned(),
        // `SpawnError` is `#[non_exhaustive]`: a code with no arm here is a
        // vocabulary this client does not have, i.e. version skew.
        _ => format!(
            "spawn failed: {}",
            crate::explain::unexpected_reply("SPAWN_RESOURCE")
        ),
    }
}

/// The session a Terminal belongs to, read out of a `GET_STATE` snapshot
/// ([`crate::resource::session_of`]).
#[must_use]
pub fn ownership_for_terminal(
    snapshot: &SessionSnapshot,
    terminal: &ResourceId,
) -> Option<SessionId> {
    crate::resource::session_of(snapshot, terminal)
}

/// The name of the session a Terminal belongs to, read out of a `GET_STATE`
/// snapshot.
#[must_use]
pub fn session_name_for_terminal(
    snapshot: &SessionSnapshot,
    terminal: &ResourceId,
) -> Option<String> {
    let session = ownership_for_terminal(snapshot, terminal)?;
    snapshot
        .sessions
        .iter()
        .find(|candidate| candidate.id == session)
        .map(|session| session.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::agent_spawn_frame;
    use phux_protocol::wire::frame::ErrorCode;

    /// A spawn answered with an unreadable reply leaves its outcome unknown:
    /// never folded into a refusal, and the message points at `phux ls`.
    #[tokio::test]
    async fn an_unreadable_spawn_answer_is_an_unknown_outcome() {
        let spec = crate::testkit::ScriptSpec::new()
            .refuse_spawn(ErrorCode::UNREADABLE_REPLY, "reply carried an unknown tag");
        let temp = tempfile::TempDir::new().expect("tempdir");
        let (socket, server) = crate::testkit::serve_one(temp.path(), spec);
        let (result, _degradation) = spawn_on(&socket, &agent_spawn_frame())
            .await
            .expect("transport");
        let SpawnResult::Err(error) = &result else {
            panic!("got {result:?}");
        };
        assert!(spawn_outcome_unknown(error), "got {result:?}");
        assert!(spawn_error_message(error).contains("phux ls"));
        server.await.expect("scripted server");
    }

    /// A spawn refused by a correlated `ERROR` (a satellite) or by its own
    /// `SpawnFailed` reply (a scoped denial) ends with the refusal instead
    /// of wedging.
    #[tokio::test]
    async fn a_refused_spawn_ends_with_its_refusal() {
        let refusing = crate::testkit::ScriptSpec::new().refuse_spawn(
            ErrorCode::UnsupportedSatelliteRoute,
            "no satellite route to build-box",
        );
        let denying = crate::testkit::ScriptSpec::new().spawn_result(SpawnResult::Err(
            SpawnError::SpawnFailed("permission denied".to_owned()),
        ));
        for (spec, expected) in [
            (refusing, "no satellite route to build-box"),
            (denying, "permission denied"),
        ] {
            let temp = tempfile::TempDir::new().expect("tempdir");
            let (socket, server) = crate::testkit::serve_one(temp.path(), spec);
            let (result, _degradation) = tokio::time::timeout(
                std::time::Duration::from_secs(20),
                spawn_on(&socket, &agent_spawn_frame()),
            )
            .await
            .expect("a refused spawn must return, not wedge")
            .expect("transport");
            assert!(
                matches!(
                    &result,
                    SpawnResult::Err(SpawnError::SpawnFailed(reason)) if reason.contains(expected)
                ),
                "got {result:?}"
            );
            server.await.expect("scripted server");
        }
    }

    #[test]
    fn own_terminal_id_for_scopes_pane_ids_to_the_same_server_socket() -> std::io::Result<()> {
        let dir = tempfile::TempDir::new()?;
        let a = dir.path().join("a.sock");
        let b = dir.path().join("b.sock");
        std::fs::write(&a, b"")?;
        let link = dir.path().join("a-link.sock");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&a, &link)?;

        assert_eq!(own_terminal_id_for(Some("5"), Some(&a), &a), Some(5));
        assert_eq!(own_terminal_id_for(Some("@5"), Some(&a), &a), Some(5));
        #[cfg(unix)]
        assert_eq!(own_terminal_id_for(Some("5"), Some(&link), &a), Some(5));
        assert_eq!(own_terminal_id_for(Some("5"), None, &a), Some(5));
        assert_eq!(
            own_terminal_id_for(Some("5"), Some(Path::new("")), &a),
            Some(5)
        );
        assert_eq!(
            own_terminal_id_for(Some("5"), Some(&a), &b),
            None,
            "pane id from another server's PHUX_SOCKET must not cross servers"
        );
        for bad in ["", "@", "0", "@0", "x", "@@5", "5x", "host/@5"] {
            assert_eq!(own_terminal_id_for(Some(bad), Some(&a), &a), None, "{bad}");
        }
        assert_eq!(own_terminal_id_for(None, Some(&a), &a), None);
        Ok(())
    }
}
