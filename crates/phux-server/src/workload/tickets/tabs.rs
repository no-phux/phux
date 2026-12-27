//! A guest who comes in a browser (`docs/security.md#guests-in-a-browser`).
//!
//! The list of guests says who it is, for which block and for how long, as for
//! any other guest. What the link carries, and then the tab, is in the pairing
//! store ([`crate::auth::mint_guest_ticket`]), which the guest's entry names.
//! So neither file has anything in it that a phux from before can't read.

use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use phux_config::machine_policy::MachinePolicy;
use phux_core::block::BlockKey;

use super::guests::{self, Invite, May};
use super::{MintedTicket, WorkloadError};
use crate::auth::{self, AuthError};

/// The longest that a guest in a browser can come, from the invitation on.
pub const TAB_SECONDS: i64 = 24 * 60 * 60;

/// Why somebody is not invited to type.
const ONLY_LOOKS: &str = "on this computer a guest in a browser may only look: it is managed, or \
                          has a certificate authority that was set by hand. Its administrator can \
                          allow it with allow-browser-guests-type in the machine policy";

/// What decides whether a guest without a client certificate may type here.
#[derive(Debug, Clone, Copy)]
struct Machine {
    /// What the machine policy says of it, when there is one.
    policy: Option<bool>,
    /// An organization's certificates are trusted here.
    has_organization: bool,
    /// A `PHUX_WORKLOAD_*` variable names where the authority is.
    names_authority: bool,
}

impl Machine {
    fn read(registry: &Path) -> Self {
        Self {
            policy: MachinePolicy::read().allows_browser_guests_to_type(),
            has_organization: crate::workload::has_org_roots(registry),
            names_authority: crate::workload::is_authority_named(|name| std::env::var_os(name)),
        }
    }

    /// Every server with a door for others asks them for a certificate. That
    /// alone does not say that somebody wants nobody without one to type.
    const fn lets_type(self) -> bool {
        match self.policy {
            Some(allowed) => allowed,
            None => !self.has_organization && !self.names_authority,
        }
    }
}

/// Refuse what a guest in a browser may not have on this computer.
///
/// # Errors
///
/// [`WorkloadError::Guest`], which says why.
pub fn may_in_browser(registry: &Path, may: May) -> Result<(), WorkloadError> {
    let refused = match may {
        May::Look => return Ok(()),
        May::Type if Machine::read(registry).lets_type() => return Ok(()),
        May::Type => ONLY_LOOKS,
        May::Start => "a guest in a browser can look or type, and not start anything",
    };
    Err(WorkloadError::Guest(refused.to_owned()))
}

/// Mint a ticket for `whom` to use in a browser within `ticket_seconds`. They
/// can come for `seconds`, and for [`TAB_SECONDS`] at most.
///
/// # Errors
///
/// As for [`guests::invite`], and when that is not allowed in a browser.
pub fn invite_to_browser(
    registry: &Path,
    tokens: &Path,
    whom: &Invite,
    seconds: i64,
    ticket_seconds: i64,
) -> Result<MintedTicket, WorkloadError> {
    may_in_browser(registry, whom.may)?;
    let seconds = seconds.min(TAB_SECONDS);
    let ticket_seconds = ticket_seconds.min(seconds);
    if ticket_seconds <= 0 {
        return Err(WorkloadError::InvalidExpiry);
    }
    let now = Timestamp::now();
    let first_use_by = now + SignedDuration::from_secs(ticket_seconds);
    let ends = now + SignedDuration::from_secs(seconds);
    let made = auth::mint_guest_ticket(tokens, first_use_by, ends).map_err(|why| broken(&why))?;
    match guests::invite_with(registry, whom, seconds, ticket_seconds, &made.id) {
        Ok(id) => Ok(MintedTicket {
            id,
            secret_hex: made.secret().to_owned(),
            expires_at: first_use_by.as_second(),
        }),
        Err(why) => {
            // Without an entry it lets nobody in.
            end(tokens, &made.id)?;
            Err(why)
        }
    }
}

fn broken(why: &AuthError) -> WorkloadError {
    WorkloadError::Guest(format!("the pairing store: {why}"))
}

/// Take back what `bearer` is in the pairing store at `tokens`.
pub(super) fn end(tokens: &Path, bearer: &str) -> Result<(), WorkloadError> {
    if !tokens.exists() {
        return Ok(());
    }
    match auth::revoke_credential(tokens, bearer) {
        Ok(_) | Err(AuthError::CredentialNotFound(_)) => Ok(()),
        Err(why) => Err(broken(&why)),
    }
}

/// What the guest in a tab may do now.
#[derive(Debug, Clone)]
pub(crate) struct Tab {
    /// What others read of who it is.
    pub(crate) subject: String,
    block: BlockKey,
    may: May,
}

impl Tab {
    /// The one scope they have.
    pub(crate) fn scope(&self) -> String {
        self.may.scope(self.block)
    }
}

/// The guest whose tab has the credential `bearer` of the pairing store, if
/// they may still come. It is read at every dial, from nothing that the tab or
/// its credential says.
pub(crate) fn tab_of(registry: &Path, bearer: &str) -> Option<Tab> {
    let (subject, block, may) = guests::entry_with(registry, bearer)
        .inspect_err(|why| tracing::warn!(%why, "the list of guests can't be read; refusing one"))
        .ok()??;
    may_in_browser(registry, may)
        .inspect_err(|why| tracing::info!(%why, "a guest was refused"))
        .ok()?;
    Some(Tab {
        subject,
        block,
        may,
    })
}

#[cfg(test)]
mod tests;
