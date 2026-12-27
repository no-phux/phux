use phux_client_runtime::control::mint_operation;
use phux_protocol::ids::{ResourceKey, ResourceKind, SessionKey};
use phux_protocol::wire::frame::{
    ArrangementDoc, Command, Committed, ExitPolicy, LaunchMode, LaunchSpec,
};

use crate::attach::connection::Connection;

#[cfg(doc)]
use super::OrgInventory;
use super::edit::{Edit, FIRST_REQUEST_ID, run_cas};
use super::{OrgError, commit};

/// `phux rm` for a resource: remove an inactive resource record.
///
/// # Errors
///
/// `EXECUTION_UNCERTAIN` for a lost activation; a refusal when it still
/// runs; transport failures.
pub(crate) async fn remove_resource(
    conn: &mut Connection,
    resource: ResourceKey,
) -> Result<Committed, OrgError> {
    let operation = mint_operation();
    let command = Command::ResourceRemove {
        operation,
        resource,
    };
    commit(conn, FIRST_REQUEST_ID, command).await
}

/// `phux rm` for a session: delete an empty session.
///
/// # Errors
///
/// `NOT_EMPTY` while it has members; transport failures.
pub async fn delete_session(
    conn: &mut Connection,
    session: SessionKey,
) -> Result<Committed, OrgError> {
    let operation = mint_operation();
    let command = Command::SessionDelete { operation, session };
    commit(conn, FIRST_REQUEST_ID, command).await
}

/// `phux project link` / `unlink`: set or clear a session's project link
/// (`SESSION_SET_PROJECT`; the last writer wins).
///
/// # Errors
///
/// `INVALID_ARGUMENT` for a blank,
/// over-long or control-character label; transport failures.
pub async fn set_session_project(
    conn: &mut Connection,
    session: SessionKey,
    project: Option<&str>,
) -> Result<Committed, OrgError> {
    let command = Command::SessionSetProject {
        operation: mint_operation(),
        session,
        project: project.map(str::to_owned),
    };
    commit(conn, FIRST_REQUEST_ID, command).await
}

/// Create one resource record of `kind` in `session` (`RESOURCE_CREATE`).
///
/// It starts from `launch`, or, under [`LaunchMode::Deferred`], stays a
/// dormant record holding `launch` until [`relaunch`] or [`restore`] starts
/// it. Process records are retained on exit; other kinds are removed.
///
/// # Errors
///
/// A refusal (an unknown session, a deferred create with no `launch`);
/// transport failures.
pub async fn create_resource(
    conn: &mut Connection,
    session: SessionKey,
    kind: ResourceKind,
    launch: Option<LaunchSpec>,
    launch_mode: LaunchMode,
) -> Result<Committed, OrgError> {
    commit(
        conn,
        FIRST_REQUEST_ID,
        Command::ResourceCreate {
            placement: None,
            operation: mint_operation(),
            session,
            kind,
            launch: launch.map(Box::new),
            name: None,
            on_exit: if kind == ResourceKind::Process {
                ExitPolicy::Retain
            } else {
                ExitPolicy::Remove
            },
            launch_mode,
            retain_secs: None,
        },
    )
    .await
}

/// Replace `session`'s arrangement with `document` (key space), against
/// its current revision.
///
/// # Errors
///
/// [`OrgError::NotFound`] when the session has no arrangement; a refusal
/// for a document naming a non-member; transport failures.
pub async fn replace_session_arrangement(
    conn: &mut Connection,
    session: SessionKey,
    document: &ArrangementDoc,
) -> Result<Committed, OrgError> {
    run_cas(conn, Edit::ReplaceArrangement(session, document)).await
}
