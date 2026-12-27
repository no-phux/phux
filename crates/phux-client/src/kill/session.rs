use phux_protocol::ids::{IdempotencyKey, SessionKey};
use phux_protocol::wire::frame::{Command, Refusal};

use crate::attach::connection::Connection;
use crate::org::{self, OrgError, OrgOutcome};
use crate::selector;

use super::selection::{KillError, KillIdentity, Selected};

/// Kill the whole session `session` with one `SESSION_KILL`.
///
/// A receipt acknowledges close intent; a disconnect cannot prove an end.
///
/// # Errors
///
/// [`KillError::Miss`] when the session is gone,
/// [`KillError::Refused`] for any other refusal, [`KillError::Org`] for a
/// transport failure.
pub(crate) async fn kill_session(
    conn: &mut Connection,
    session: SessionKey,
    label: &str,
) -> Result<Selected, KillError> {
    kill_session_keyed(conn, session, label, org::mint_operation()).await
}

pub(super) async fn kill_session_keyed(
    conn: &mut Connection,
    session: SessionKey,
    label: &str,
    operation: IdempotencyKey,
) -> Result<Selected, KillError> {
    let label = format!("session '{label}'");
    let command = Command::SessionKill { operation, session };
    match org::request(conn, 2, command).await {
        Ok((OrgOutcome::Committed(receipt), degradation)) => Ok(Selected {
            recovery: Some(
                KillIdentity::new(Some(operation))
                    .recovery(crate::recovery::EffectCertainty::Applied),
            ),
            interleaved: degradation.notices().to_vec(),
            killed: receipt.members,
        }),
        Ok((OrgOutcome::Refused(Refusal::NotFound), _)) => Err(KillError::Miss {
            target: label,
            miss: selector::Miss::default(),
        }),
        Ok((OrgOutcome::NotSent { reason }, degradation)) => Err(KillError::NotSent {
            target: label,
            identity: KillIdentity::new(Some(operation)),
            message: reason,
            interleaved: degradation.notices().to_vec(),
        }),
        Ok((OrgOutcome::Accepted, degradation)) => Ok(Selected {
            recovery: Some(
                KillIdentity::new(Some(operation))
                    .recovery(crate::recovery::EffectCertainty::Applied),
            ),
            interleaved: degradation.notices().to_vec(),
            killed: None,
        }),
        Ok((OrgOutcome::Unknown { reason }, degradation)) => Err(unknown(
            &label,
            Some(operation),
            reason,
            degradation.notices().to_vec(),
        )),
        Ok((OrgOutcome::Value(value), degradation)) => Err(unknown(
            &label,
            Some(operation),
            format!("unexpected reply: {value:?}"),
            degradation.notices().to_vec(),
        )),
        Ok((outcome, degradation)) => Err(KillError::Refused {
            identity: KillIdentity::new(Some(operation)),
            label,
            message: match outcome {
                OrgOutcome::Refused(refusal) => org::refusal_sentence(&refusal),
                OrgOutcome::Error { message, .. } => message,
                other => format!("{other:?}"),
            },
            interleaved: degradation.notices().to_vec(),
        }),
        Err(err @ OrgError::OutcomeUnknown { .. }) => Err(KillError::OutcomeUnknown {
            results: None,
            target: label,
            identity: KillIdentity::new(Some(operation)),
            message: err.to_string(),
            interleaved: Vec::new(),
        }),
        Err(err) => Err(KillError::Org(err)),
    }
}

fn unknown(
    target: &str,
    key: Option<IdempotencyKey>,
    message: String,
    interleaved: Vec<String>,
) -> KillError {
    KillError::OutcomeUnknown {
        target: target.to_owned(),
        identity: KillIdentity::new(key),
        message,
        results: None,
        interleaved,
    }
}
