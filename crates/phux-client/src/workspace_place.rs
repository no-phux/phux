//! Project tag and satellite spawn for `phux workspace` save and restore.
//!
//! The server stores `phux.session.project/v1` and does not interpret it.
//! A satellite on a restored pane is the session host recorded at save time.
//! `None` and `""` stay on the attached server.

use std::collections::HashMap;
use std::path::Path;

use phux_protocol::wire::frame::{
    SESSION_DIRECTORY_KEY, SESSION_HOST_KEY, SESSION_PROJECT_KEY, Scope, decode_session_directory,
    decode_session_host, decode_session_project, encode_session_directory, encode_session_host,
    encode_session_project,
};

use crate::attach::AttachError;
use crate::attach::connection::Connection;

/// Why [`set_session_project`] did not land the tag.
#[derive(Debug, thiserror::Error)]
pub enum SessionProjectError {
    /// The socket could not be reached, or a frame failed in transit.
    #[error("could not set the project tag: {0}")]
    Transport(#[from] AttachError),
    /// The confirming read was refused.
    #[error("server refused the project tag: {0}")]
    Refused(String),
    /// The read-back bytes were not the value just written.
    #[error("project tag for session {name:?} did not read back as {project:?}")]
    Mismatch {
        /// Session the write named.
        name: String,
        /// Project the write named.
        project: String,
    },
}

/// The one stored `phux.session.project/v1` value, keyed by session name.
///
/// The spec keeps a single global value, so the map has at most one entry.
/// A missing server or an empty value yields an empty map: save still writes
/// the rest of the archive.
pub async fn fetch_project_by_session(socket_path: &Path) -> HashMap<String, String> {
    fetch_named_tag(socket_path, SESSION_PROJECT_KEY, decode_session_project).await
}

/// The stored `phux.session.host/v1` value, keyed by session name.
///
/// Same shape as [`fetch_project_by_session`]: at most one entry, and a
/// missing server yields an empty map.
pub async fn fetch_host_by_session(socket_path: &Path) -> HashMap<String, String> {
    fetch_named_tag(socket_path, SESSION_HOST_KEY, decode_session_host).await
}

/// The stored `phux.session.directory/v1` value, keyed by session name.
///
/// Same shape as [`fetch_project_by_session`]: at most one entry, and a
/// missing server yields an empty map.
pub async fn fetch_directory_by_session(socket_path: &Path) -> HashMap<String, String> {
    fetch_named_tag(socket_path, SESSION_DIRECTORY_KEY, decode_session_directory).await
}

async fn fetch_named_tag(
    socket_path: &Path,
    key: &str,
    decode: fn(&[u8]) -> Option<(&str, &str)>,
) -> HashMap<String, String> {
    let mut tags = HashMap::new();
    let Ok(mut conn) = Connection::connect(socket_path).await else {
        return tags;
    };
    let stored = read_tag(&mut conn, key).await;
    drop(conn);
    if let Some((name, value)) = stored.as_deref().and_then(decode) {
        tags.insert(name.to_owned(), value.to_owned());
    }
    tags
}

/// Write `phux.session.project/v1` for `name` and read it back.
///
/// `SET_METADATA` has no reply, so the read is what proves the tag landed.
///
/// # Errors
///
/// [`SessionProjectError`] when the server cannot be reached, refuses the
/// read, or returns a different value.
pub async fn set_session_project(
    socket_path: &Path,
    name: &str,
    project: &str,
) -> Result<(), SessionProjectError> {
    set_named_tag(
        socket_path,
        SESSION_PROJECT_KEY,
        name,
        project,
        encode_session_project,
    )
    .await
}

/// Write `phux.session.host/v1` for `name` and read it back.
///
/// # Errors
///
/// [`SessionProjectError`] when the server cannot be reached, refuses the
/// read, or returns a different value.
pub async fn set_session_host(
    socket_path: &Path,
    name: &str,
    host: &str,
) -> Result<(), SessionProjectError> {
    set_named_tag(
        socket_path,
        SESSION_HOST_KEY,
        name,
        host,
        encode_session_host,
    )
    .await
}

/// Write `phux.session.directory/v1` for `name` and read it back.
///
/// # Errors
///
/// [`SessionProjectError`] when the server cannot be reached, refuses the
/// read, or returns a different value.
pub async fn set_session_directory(
    socket_path: &Path,
    name: &str,
    directory: &str,
) -> Result<(), SessionProjectError> {
    set_named_tag(
        socket_path,
        SESSION_DIRECTORY_KEY,
        name,
        directory,
        encode_session_directory,
    )
    .await
}

async fn set_named_tag(
    socket_path: &Path,
    key: &str,
    name: &str,
    value: &str,
    encode: fn(&str, &str) -> Vec<u8>,
) -> Result<(), SessionProjectError> {
    let expected = encode(name, value);
    let stored = write_tag(socket_path, key, &expected).await?;
    if stored.as_deref() != Some(expected.as_slice()) {
        return Err(SessionProjectError::Mismatch {
            name: name.to_owned(),
            project: value.to_owned(),
        });
    }
    Ok(())
}

/// `SET_METADATA` has no reply. The caller reads the key back on this connection.
async fn write_tag(
    socket_path: &Path,
    key: &str,
    value: &[u8],
) -> Result<Option<Vec<u8>>, SessionProjectError> {
    let mut conn = Connection::connect(socket_path).await?;
    let (answer, _) = conn
        .set_metadata_confirmed(1, Scope::Global, key, value.to_vec())
        .await?
        .into_parts();
    let stored = answer.map_err(|err| SessionProjectError::Refused(err.to_string()))?;
    drop(conn);
    Ok(stored)
}

async fn read_tag(conn: &mut Connection, key: &str) -> Option<Vec<u8>> {
    let reply = conn
        .request_metadata(1, Scope::Global, key.to_owned())
        .await
        .ok()?;
    let (answer, _) = reply.into_parts();
    answer.ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_protocol::wire::frame::FrameKind;

    #[tokio::test]
    async fn set_session_project_round_trips_through_the_server_store() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (socket, server) =
            crate::testkit::serve_one(dir.path(), crate::testkit::ScriptSpec::new());
        set_session_project(&socket, "api", "phux")
            .await
            .expect("tag lands");
        let seen = server.await.expect("scripted server task");
        let value = encode_session_project("api", "phux");
        assert!(
            seen.iter().any(|frame| matches!(
                frame,
                FrameKind::SetMetadata {
                    scope: Scope::Global,
                    key,
                    value: stored,
                    ..
                } if key == SESSION_PROJECT_KEY && stored == &value
            )),
            "expected the project write; sent {seen:?}"
        );
    }

    #[tokio::test]
    async fn fetch_project_by_session_reads_the_stored_tag() {
        let dir = tempfile::tempdir().expect("temp dir");
        let spec = crate::testkit::ScriptSpec::new().stored_metadata(
            Scope::Global,
            SESSION_PROJECT_KEY,
            encode_session_project("api", "phux"),
        );
        let (socket, server) = crate::testkit::serve_one(dir.path(), spec);
        let projects = fetch_project_by_session(&socket).await;
        let _ = server.await.expect("scripted server task");
        assert_eq!(projects.get("api").map(String::as_str), Some("phux"));
    }

    #[tokio::test]
    async fn set_session_project_refuses_a_read_back_that_does_not_match() {
        let dir = tempfile::tempdir().expect("temp dir");
        let spec = crate::testkit::ScriptSpec::new()
            .drop_metadata_writes(Scope::Global, SESSION_PROJECT_KEY)
            .stored_metadata(
                Scope::Global,
                SESSION_PROJECT_KEY,
                encode_session_project("api", "other"),
            );
        let (socket, server) = crate::testkit::serve_one(dir.path(), spec);
        let err = set_session_project(&socket, "api", "phux")
            .await
            .expect_err("mismatched read-back");
        let _ = server.await.expect("scripted server task");
        assert!(matches!(err, SessionProjectError::Mismatch { .. }));
    }
}
