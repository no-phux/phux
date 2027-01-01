//! `phux pair --confirm`: a claimed ticket waits for the person to match
//! the code both screens show.

use std::path::Path;

use super::{WorkloadError, commit, load};
use crate::secure_file;

pub use phux_dial::enroll::CONFIRM_WAIT;

/// The six-digit code both screens show for a ticket enrollment, from the
/// ticket and the CSR's public key; `None` for a CSR that does not parse.
#[must_use]
pub fn pairing_code(secret: &[u8], csr_der: &[u8]) -> Option<String> {
    use x509_parser::prelude::FromDer as _;
    let (_, csr) =
        x509_parser::certification_request::X509CertificationRequest::from_der(csr_der).ok()?;
    let spki = csr.certification_request_info.subject_pki.raw;
    Some(phux_dial::enroll::pairing_code(secret, spki))
}

/// Hold the unspent ticket `id` for the person's approval: its claim waits
/// up to [`CONFIRM_WAIT`] for [`decide_claim`]. `bearer` is the credential
/// minted beside it, which the approver releases or revokes.
///
/// # Errors
///
/// [`WorkloadError::NotFound`] for an unknown or spent handle, or a store
/// failure.
pub fn require_confirmation(path: &Path, id: &str, bearer: &str) -> Result<(), WorkloadError> {
    secure_file::with_lock(path, |held| {
        let mut file = load(path)?;
        let ticket = file
            .tickets
            .iter_mut()
            .find(|ticket| ticket.id == id && ticket.used_at.is_none())
            .ok_or_else(|| WorkloadError::NotFound(id.to_owned()))?;
        ticket.confirm_bearer = Some(bearer.to_owned());
        commit(path, &file, held)
    })
}

/// A device's claim on a confirm ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    /// The ticket's handle.
    pub ticket: String,
    /// The code the device shows.
    pub code: String,
    /// The bearer credential held beside the ticket.
    pub bearer: String,
    /// When it was claimed (Unix seconds).
    pub claimed_at: i64,
    /// The person's answer, once given.
    pub approved: Option<bool>,
}

/// Every claimed confirm ticket in the store at `path`.
///
/// # Errors
///
/// A store failure.
pub fn claims(path: &Path) -> Result<Vec<Claim>, WorkloadError> {
    Ok(load(path)?
        .tickets
        .into_iter()
        .filter_map(|ticket| {
            Some(Claim {
                ticket: ticket.id,
                code: ticket.claim_code?,
                bearer: ticket.confirm_bearer?,
                claimed_at: ticket.used_at?,
                approved: ticket.approved,
            })
        })
        .collect())
}

/// Answer the claim on ticket `id`. `Ok(false)` when it was already answered
/// or is not a claim (nothing is written).
///
/// # Errors
///
/// A store failure.
pub fn decide_claim(path: &Path, id: &str, approve: bool) -> Result<bool, WorkloadError> {
    secure_file::with_lock(path, |held| {
        let mut file = load(path)?;
        let Some(ticket) = file.tickets.iter_mut().find(|ticket| {
            ticket.id == id && ticket.claim_code.is_some() && ticket.approved.is_none()
        }) else {
            return Ok(false);
        };
        ticket.approved = Some(approve);
        commit(path, &file, held)?;
        Ok(true)
    })
}

/// Wait up to `wait` for the person to approve the claim on ticket `id`.
/// Rejected or unanswered is refused like a spent ticket, and the ticket
/// stays spent.
pub(super) fn await_approval(
    path: &Path,
    id: &str,
    wait: std::time::Duration,
) -> Result<(), WorkloadError> {
    let deadline = std::time::Instant::now() + wait;
    let mut timed_out = false;
    loop {
        let approved = load(path)?
            .tickets
            .into_iter()
            .find(|ticket| ticket.id == id)
            .and_then(|ticket| ticket.approved);
        match approved {
            Some(true) => return Ok(()),
            Some(false) => break,
            // Answered just before the timeout: the read above saw it.
            // Still nothing (the claim is gone) is a no.
            None if timed_out => break,
            // No answer is a no, recorded so the waiting `phux pair` stops.
            // An approval racing it loses: `decide_claim` answers once.
            None if std::time::Instant::now() >= deadline => {
                if decide_claim(path, id, false)? {
                    break;
                }
                timed_out = true;
            }
            None => std::thread::sleep(std::time::Duration::from_millis(250)),
        }
    }
    Err(WorkloadError::NotFound("enrollment ticket".to_owned()))
}
