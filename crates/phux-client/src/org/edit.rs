use phux_client_core::org_ops::OrgOutcome;
use phux_client_runtime::control::mint_operation;
use phux_protocol::ids::{OperationId, Revision, SessionKey};
use phux_protocol::wire::frame::{
    ArrangementDoc, Command, Committed, OrgFilter, Refusal, SessionRecord,
};

use crate::attach::connection::Connection;

use super::inventory::{OrgInventory, arrangement, fetch};
use super::{MAX_CAS_ATTEMPTS, OrgError, outcome_error, request};

/// First request id the helpers below allocate from; clear of the small ids
/// other verbs use on the same connection.
pub(super) const FIRST_REQUEST_ID: u32 = 0x6f00;

/// Re-read one session's records (`OrgFilter::Session`).
async fn session_view(
    conn: &mut Connection,
    session: SessionKey,
) -> Result<OrgInventory, OrgError> {
    fetch(conn, OrgFilter::Session(session), FIRST_REQUEST_ID).await
}

fn session_in(view: &OrgInventory, key: &SessionKey) -> Result<SessionRecord, OrgError> {
    view.session(key)
        .cloned()
        .ok_or_else(|| OrgError::NotFound(key.to_string()))
}

/// `ARRANGEMENT_REPLACE` of `session`'s arrangement at its current revision.
async fn replace_command(
    conn: &mut Connection,
    operation: OperationId,
    session: SessionKey,
    document: &ArrangementDoc,
) -> Result<Command, OrgError> {
    let record = session_in(&session_view(conn, session).await?, &session)?;
    let key = record
        .arrangement
        .ok_or_else(|| OrgError::NotFound(format!("arrangement of {session}")))?;
    let current = arrangement(conn, FIRST_REQUEST_ID, key).await?;
    Ok(Command::ArrangementReplace {
        operation,
        arrangement: key,
        expected: current.revision,
        document: document.clone(),
        slot_tabs: false,
    })
}

/// Put `document` in the place of `session`'s arrangement, against fresh records until it does not conflict, at most
/// [`MAX_CAS_ATTEMPTS`] times. An `ACCEPTED` reply (a relaunch whose start
/// follows as events) reads as a receipt under the command's operation.
pub(super) async fn run_cas(
    conn: &mut Connection,
    session: SessionKey,
    document: &ArrangementDoc,
) -> Result<Committed, OrgError> {
    let mut current = Revision::default();
    for _ in 0..MAX_CAS_ATTEMPTS {
        let command = replace_command(conn, mint_operation(), session, document).await?;
        let operation = command.idempotency_key().copied();
        match request(conn, FIRST_REQUEST_ID, command).await?.0 {
            OrgOutcome::Committed(committed) => return Ok(*committed),
            OrgOutcome::Accepted => {
                return operation
                    .map(|operation| Committed::new(operation, Revision::default()))
                    .ok_or_else(|| {
                        OrgError::Unexpected("accepted without an operation".to_owned())
                    });
            }
            OrgOutcome::Refused(Refusal::Conflict { current: now }) => current = now,
            other => return Err(outcome_error(other)),
        }
    }
    Err(OrgError::Refused(Refusal::Conflict { current }))
}
