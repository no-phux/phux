//! How what a guest was given is taken back.

use std::path::Path;

use jiff::Timestamp;
use phux_core::block::{BlockKey, HostKey};

use super::{
    Guest, GuestState, WorkloadError, WorkloadRegistry, change, guests, guests_path, load, tabs,
};

/// Take back what the guest `id` has: the link, or what they enrolled with it.
/// `false` when that was done before. After an error it is to be done again.
///
/// # Errors
///
/// [`WorkloadError::NotFound`], or a store failure.
pub fn end_guest(registry: &Path, tokens: &Path, id: &str) -> Result<bool, WorkloadError> {
    let now = Timestamp::now().as_second();
    let file = load(&guests_path(registry))?;
    let ticket = file.tickets.into_iter().find(|ticket| ticket.id == id);
    let bearer = ticket.and_then(|ticket| ticket.guest?.bearer);
    // In a browser that is all they have, and an open connection ends with it.
    let token = bearer.map_or(Ok(()), |bearer| tabs::end(tokens, &bearer));
    let ended = end_entry(registry, id, now);
    token.and(ended)
}

pub(in crate::workload::tickets) fn end_entry(
    registry: &Path,
    id: &str,
    now: i64,
) -> Result<bool, WorkloadError> {
    // The ticket first: who is enrolling right now looks there afterwards.
    let (newly, credential) = change(registry, id, |ticket| {
        let newly = ticket.revoked_at.is_none();
        ticket.revoked_at.get_or_insert(now);
        let guest = ticket.guest.as_ref();
        (newly, guest.and_then(|guest| guest.credential.clone()))
    })?;
    let Some(credential) = credential else {
        return Ok(newly);
    };
    match WorkloadRegistry::revoke(registry, &credential) {
        Ok(revoked) => Ok(newly || revoked.newly_revoked),
        // It was not enrolled yet, and is not going to be.
        Err(WorkloadError::NotFound(_)) => Ok(newly),
        Err(why) => Err(why),
    }
}

/// Take back what everybody has who was invited to a block of `host` that is
/// gone, and finish with whom that was only begun. Says how many that were.
///
/// # Errors
///
/// The first store failure. The others are ended all the same.
pub fn end_guests(
    registry: &Path,
    tokens: &Path,
    host: HostKey,
    is_gone: impl Fn(BlockKey) -> bool,
) -> Result<usize, WorkloadError> {
    let has_to_go = |guest: &Guest| {
        let could_come = matches!(guest.state, GuestState::Invited | GuestState::Active);
        could_come && guest.host == host && (guest.is_taken_back || is_gone(guest.block))
    };
    let gone: Vec<_> = guests(registry, tokens)?
        .into_iter()
        .filter(has_to_go)
        .collect();
    let mut ended = Ok(gone.len());
    for guest in &gone {
        if let Err(why) = end_guest(registry, tokens, &guest.id) {
            ended = ended.and(Err(why));
        }
    }
    ended
}
