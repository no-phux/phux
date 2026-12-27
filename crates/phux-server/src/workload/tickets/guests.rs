//! `phux pair --only BLOCK`: a link for one person and one block.
//!
//! Its ticket enrolls a credential that names that block and nothing else.
//! These tickets are in a file of their own: a phux from before them can't read
//! a store that has one, and would refuse everybody's.
//!
//! A ticket stays in there for as long as its credential does. So it says who
//! has been invited where, and what has to end with the block.

use std::path::{Path, PathBuf};

use jiff::Timestamp;
use phux_core::block::BlockKey;
use serde::{Deserialize, Serialize};

use super::{Enrolls, MintedTicket, TicketRecord, WorkloadError, commit, load};
use crate::secure_file;
use crate::workload::{EnrolledFor, WorkloadRegistry};

/// File name beside the workload registry.
const GUESTS_FILE: &str = "guests";

/// Longest name of a guest, in characters.
const MAX_NAME: usize = 40;

/// What the name of every guest ends with, so none looks like the owner's.
const MARK: &str = "(guest)";

/// Names that phux itself says of somebody.
const TAKEN: [&str; 10] = [
    "owner", "you", "me", "phux", "system", "server", "agent", "admin", "root", "guest",
];

/// What a guest may do in the block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum May {
    /// See it.
    Look,
    /// Also type into it, and use what it offers to who types.
    Type,
    /// See it, and start what the owner left in it once that has ended.
    Start,
}

impl May {
    /// The one scope that says so.
    #[must_use]
    pub fn scope(self, block: BlockKey) -> String {
        let verbs = match self {
            Self::Look => "observe",
            Self::Type => "observe,input",
            Self::Start => "create,observe",
        };
        format!("{verbs}@resource:{block}")
    }

    /// The word for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Look => "look",
            Self::Type => "type",
            Self::Start => "start",
        }
    }

    /// Whom a credential for that is recorded for. A program starts things.
    pub(super) const fn who(self) -> EnrolledFor {
        match self {
            Self::Look | Self::Type => EnrolledFor::Human,
            Self::Start => EnrolledFor::Automation,
        }
    }
}

/// Whom to invite, and to what.
#[derive(Debug, Clone)]
pub struct Invite {
    /// The block.
    pub block: BlockKey,
    /// What it is called now, for the list of guests.
    pub called: String,
    /// What they may do.
    pub may: May,
    /// What others read of who it is.
    pub name: Option<String>,
}

/// The part of a ticket that only a guest's has.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GuestPart {
    block: BlockKey,
    called: String,
    pub(super) may: May,
    pub(super) subject: String,
    /// The token that was made for the same link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bearer: Option<String>,
    /// What was enrolled with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credential: Option<String>,
}

impl GuestPart {
    fn of(invite: &Invite) -> Result<Self, WorkloadError> {
        let name = invite.name.as_deref().map(checked).transpose()?;
        Ok(Self {
            block: invite.block,
            called: invite.called.clone(),
            may: invite.may,
            subject: name.map_or_else(|| "a guest".to_owned(), |name| format!("{name} {MARK}")),
            bearer: None,
            credential: None,
        })
    }

    /// Refuse a name that somebody else has in the same block.
    pub(super) fn is_new_among(
        &self,
        tickets: &[TicketRecord],
        now: i64,
    ) -> Result<(), WorkloadError> {
        let same = |ticket: &&TicketRecord| {
            let guest = ticket.guest.as_ref();
            ticket.revoked_at.is_none()
                && ticket.is_over_at() > now
                && guest.is_some_and(|guest| {
                    guest.block == self.block
                        && guest.subject.ends_with(MARK)
                        && guest.subject.to_lowercase() == self.subject.to_lowercase()
                })
        };
        tickets.iter().find(same).map_or(Ok(()), |ticket| {
            Err(WorkloadError::Guest(format!(
                "somebody is invited there as {} already ({}); take another name, or revoke that one",
                self.subject, ticket.id
            )))
        })
    }
}

/// A name as others may read it: letters and digits, and a few signs between.
fn checked(name: &str) -> Result<&str, WorkloadError> {
    // Letters by name, and nothing to be seen.
    const EMPTY: [char; 4] = ['\u{115f}', '\u{1160}', '\u{3164}', '\u{ffa0}'];
    let name = name.trim();
    let fits = |c: char| {
        (c.is_alphanumeric() && !EMPTY.contains(&c)) || matches!(c, ' ' | '-' | '_' | '.' | '\'')
    };
    let is_name = (1..=MAX_NAME).contains(&name.chars().count())
        && name.starts_with(char::is_alphanumeric)
        && name.chars().all(fits);
    if !is_name {
        return Err(WorkloadError::Guest(format!(
            "a guest's name is 1 to {MAX_NAME} letters, digits, spaces and - _ . '"
        )));
    }
    let said = name.to_lowercase();
    let is_agents = phux_agent_rules::identity::all().iter().any(|agent| {
        let words = [Some(&agent.kind), Some(&agent.label), agent.family.as_ref()];
        words
            .into_iter()
            .flatten()
            .any(|word| word.to_lowercase() == said)
    });
    let is_user = ["USER", "LOGNAME"]
        .iter()
        .any(|name| std::env::var(name).is_ok_and(|user| user.to_lowercase() == said));
    if is_agents || is_user || TAKEN.contains(&said.as_str()) {
        return Err(WorkloadError::Guest(format!(
            "a guest can't be called {name}: phux says that of somebody else"
        )));
    }
    Ok(name)
}

/// Where the guests of the registry at `registry` are.
#[must_use]
pub fn guests_path(registry: &Path) -> PathBuf {
    registry.with_file_name(GUESTS_FILE)
}

/// Mint a ticket for `whom`. Their credential lasts `credential_seconds`.
///
/// # Errors
///
/// A name that can't be had, a lifetime that is none, or a store failure.
pub fn invite(
    registry: &Path,
    whom: &Invite,
    credential_seconds: i64,
    ticket_seconds: i64,
) -> Result<MintedTicket, WorkloadError> {
    let enrolls = Enrolls {
        scopes: vec![whom.may.scope(whom.block)],
        guest: Some(GuestPart::of(whom)?),
        ..Enrolls::default()
    };
    crate::workload::validate_scopes(&enrolls.scopes)?;
    super::mint(
        &guests_path(registry),
        enrolls,
        credential_seconds,
        ticket_seconds,
    )
}

/// Change the guest's ticket `id`.
fn change<T>(
    registry: &Path,
    id: &str,
    change: impl FnOnce(&mut TicketRecord) -> T,
) -> Result<T, WorkloadError> {
    let path = guests_path(registry);
    secure_file::with_lock(&path, |held| {
        let mut file = load(&path)?;
        let ticket = file.tickets.iter_mut().find(|ticket| ticket.id == id);
        let ticket = ticket.ok_or_else(|| WorkloadError::NotFound(id.to_owned()))?;
        let changed = change(ticket);
        commit(&path, &file, held)?;
        Ok(changed)
    })
}

/// The link with the ticket `id` has the token `bearer` too.
///
/// # Errors
///
/// [`WorkloadError::NotFound`], or a store failure.
pub fn guest_came_with(registry: &Path, id: &str, bearer: &str) -> Result<(), WorkloadError> {
    change(registry, id, |ticket| {
        if let Some(guest) = &mut ticket.guest {
            guest.bearer = Some(bearer.to_owned());
        }
    })
}

/// Note what was enrolled with the ticket `id`. If that was revoked meanwhile,
/// so is this.
pub(super) fn came(registry: &Path, id: &str, credential: &str) -> Result<(), WorkloadError> {
    let noted = change(registry, id, |ticket| {
        if let Some(guest) = &mut ticket.guest {
            guest.credential = Some(credential.to_owned());
        }
        ticket.revoked_at.is_none()
    });
    if matches!(noted, Ok(true)) {
        return Ok(());
    }
    // Nobody could find it again to revoke it.
    WorkloadRegistry::revoke(registry, credential)?;
    noted?;
    Err(WorkloadError::NotFound("enrollment ticket".to_owned()))
}

/// How far a guest is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestState {
    /// The link was not used yet.
    Invited,
    /// They can come in.
    Active,
    /// The link or the credential is too old.
    Expired,
    /// It was taken back.
    Revoked,
}

impl GuestState {
    /// The word for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Invited => "invited",
            Self::Active => "active",
            Self::Expired => "expired",
            Self::Revoked => "revoked",
        }
    }
}

/// Somebody who was invited to one block.
#[derive(Debug, Clone)]
pub struct Guest {
    /// The ticket's handle, which stays the guest's.
    pub id: String,
    /// What others read of who it is.
    pub name: String,
    /// The block.
    pub block: BlockKey,
    /// What it was called when they were invited.
    pub called: String,
    /// What they may do there.
    pub may: May,
    /// The token that came with the link.
    pub bearer: Option<String>,
    /// What they enrolled, once they did.
    pub credential: Option<String>,
    /// How far they are.
    pub state: GuestState,
    /// When the link or the credential ends (Unix seconds).
    pub until: i64,
}

/// Everybody who was invited to one block, the last a day longer than they
/// could come.
///
/// # Errors
///
/// A store failure.
pub fn guests(registry: &Path) -> Result<Vec<Guest>, WorkloadError> {
    let file = load(&guests_path(registry))?;
    if file.tickets.is_empty() {
        return Ok(Vec::new());
    }
    let records = WorkloadRegistry::load(registry)?;
    let now = Timestamp::now().as_second();
    let guests = file.tickets.into_iter().filter_map(|ticket| {
        let until = ticket.is_over_at();
        let guest = ticket.guest?;
        let record = guest.credential.as_ref().and_then(|id| {
            let mut all = records.credentials().iter();
            all.find(|record| record.id == *id)
        });
        let is_revoked = record.is_some_and(|record| record.revoked_at.is_some());
        let state = if ticket.revoked_at.is_some() || is_revoked {
            GuestState::Revoked
        } else if until <= now {
            GuestState::Expired
        } else if ticket.used_at.is_some() {
            GuestState::Active
        } else {
            GuestState::Invited
        };
        Some(Guest {
            id: ticket.id,
            name: guest.subject,
            block: guest.block,
            called: guest.called,
            may: guest.may,
            bearer: guest.bearer,
            credential: guest.credential,
            state,
            until,
        })
    });
    Ok(guests.collect())
}

/// Who may start `block` by a link, also one that was not used yet: the owner
/// made it for what is in there now.
///
/// # Errors
///
/// A store failure.
pub fn starter_of(registry: &Path, block: BlockKey) -> Result<Option<Guest>, WorkloadError> {
    let starts = |guest: &Guest| {
        guest.block == block
            && guest.may == May::Start
            && matches!(guest.state, GuestState::Invited | GuestState::Active)
    };
    Ok(guests(registry)?.into_iter().find(starts))
}

/// Whether the ticket `id` is a guest's.
///
/// # Errors
///
/// A store failure.
pub fn is_guest(registry: &Path, id: &str) -> Result<bool, WorkloadError> {
    let file = load(&guests_path(registry))?;
    Ok(file.tickets.iter().any(|ticket| ticket.id == id))
}

/// Take back what the guest `id` has: the link, or what they enrolled with it.
/// `false` when that was done before.
///
/// # Errors
///
/// [`WorkloadError::NotFound`], or a store failure.
pub fn end_guest(registry: &Path, id: &str) -> Result<bool, WorkloadError> {
    let now = Timestamp::now().as_second();
    let (newly, credential) = change(registry, id, |ticket| {
        let newly = ticket.revoked_at.is_none();
        ticket.revoked_at.get_or_insert(now);
        let guest = ticket.guest.as_ref();
        (newly, guest.and_then(|guest| guest.credential.clone()))
    })?;
    let Some(credential) = credential else {
        return Ok(newly);
    };
    let revoked = WorkloadRegistry::revoke(registry, &credential)?;
    Ok(newly || revoked.newly_revoked)
}

/// Take back what everybody has who was invited to a block that is gone, and
/// say how many that were.
///
/// # Errors
///
/// A store failure. Whoever comes after it was not ended.
pub fn end_guests(
    registry: &Path,
    is_gone: impl Fn(BlockKey) -> bool,
) -> Result<usize, WorkloadError> {
    let could_come = |guest: &Guest| {
        matches!(guest.state, GuestState::Invited | GuestState::Active) && is_gone(guest.block)
    };
    let gone: Vec<_> = guests(registry)?.into_iter().filter(could_come).collect();
    for guest in &gone {
        end_guest(registry, &guest.id)?;
    }
    Ok(gone.len())
}

#[cfg(test)]
mod tests;
