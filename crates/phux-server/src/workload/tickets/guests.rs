//! `phux pair --only BLOCK`: a link for one person and one block.
//!
//! Its ticket enrolls a credential that names that block and nothing else.
//! These tickets are in a file of their own: a phux from before them can't read
//! a store that has one, and would refuse everybody's.
//!
//! A ticket stays in there for as long as its credential does. So it says who
//! has been invited where, and what has to end with the block.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use phux_core::block::{BlockKey, HostKey};
use serde::{Deserialize, Serialize};

use super::tabs;
use super::{Enrolls, MintedTicket, TicketRecord, WorkloadError, commit, load};
use crate::auth::{TabState, guest_tabs};
use crate::secure_file;
use crate::workload::{EnrolledFor, RegisteredCredential, WorkloadRegistry, credential_id};

mod name;
use name::checked;

/// File name beside the workload registry.
const GUESTS_FILE: &str = "guests";

/// What the name of every guest ends with, so none looks like the owner's.
const MARK: &str = "(guest)";

/// Who was invited without a name.
const NOBODY: &str = "a guest";

/// Whether `subject` is what a guest's credential says of who it is.
pub(crate) fn names_a_guest(subject: &str) -> bool {
    subject == NOBODY || subject.ends_with(MARK)
}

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

    /// Who does that.
    const fn principal(self) -> EnrolledFor {
        match self {
            Self::Look | Self::Type => EnrolledFor::Human,
            Self::Start => EnrolledFor::Automation,
        }
    }
}

/// Who comes with a guest's ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newcomer {
    /// What others read of who it is.
    pub subject: String,
    /// A person, or a program.
    pub principal: EnrolledFor,
}

/// Whom to invite, and to what.
#[derive(Debug, Clone)]
pub struct Invite {
    /// The server that has the block. Several of one user share the file.
    pub host: HostKey,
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
    host: HostKey,
    block: BlockKey,
    called: String,
    may: May,
    subject: String,
    /// When what they enroll ends, however late they come (Unix seconds).
    pub(super) until: i64,
    /// The token that was made for the same link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bearer: Option<String>,
    /// What was enrolled with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credential: Option<String>,
}

impl TicketRecord {
    /// When there is nothing more to say of it. A guest's ticket says who has
    /// the credential for as long as there is one.
    pub(super) const fn is_over_at(&self) -> i64 {
        match (self.revoked_at, self.used_at) {
            (Some(at), _) => at,
            (None, Some(at)) => match &self.guest {
                Some(guest) => guest.until,
                None => at,
            },
            (None, None) => self.expires_at,
        }
    }
}

impl GuestPart {
    pub(super) fn newcomer(&self) -> Newcomer {
        Newcomer {
            subject: self.subject.clone(),
            principal: self.may.principal(),
        }
    }

    fn of(invite: &Invite, until: i64, bearer: Option<&str>) -> Result<Self, WorkloadError> {
        let name = invite.name.as_deref().map(checked).transpose()?;
        Ok(Self {
            host: invite.host,
            block: invite.block,
            called: invite.called.clone(),
            may: invite.may,
            subject: name.map_or_else(|| NOBODY.to_owned(), |name| format!("{name} {MARK}")),
            until,
            bearer: bearer.map(str::to_owned),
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
    mint(registry, whom, credential_seconds, ticket_seconds, None)
}

/// Enter `whom`, who comes with `bearer` alone. Gives the id of the guest.
///
/// The ticket that every entry has is thrown away here: no program enrolls with
/// a link for a browser.
pub(super) fn invite_with(
    registry: &Path,
    whom: &Invite,
    credential_seconds: i64,
    ticket_seconds: i64,
    bearer: &str,
) -> Result<String, WorkloadError> {
    let bearer = Some(bearer);
    Ok(mint(registry, whom, credential_seconds, ticket_seconds, bearer)?.id)
}

fn mint(
    registry: &Path,
    whom: &Invite,
    credential_seconds: i64,
    ticket_seconds: i64,
    bearer: Option<&str>,
) -> Result<MintedTicket, WorkloadError> {
    let until = Timestamp::now()
        .as_second()
        .saturating_add(credential_seconds);
    let enrolls = Enrolls {
        scopes: vec![whom.may.scope(whom.block)],
        guest: Some(GuestPart::of(whom, until, bearer)?),
        ..Enrolls::default()
    };
    crate::workload::validate_scopes(&enrolls.scopes)?;
    super::mint(
        &guests_path(registry),
        enrolls,
        credential_seconds,
        ticket_seconds.min(credential_seconds),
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

/// Who comes with `bearer` alone, to which block and for what, if they may
/// still. Their ticket counts as used from the first time on.
pub(super) fn entry_with(
    registry: &Path,
    bearer: &str,
) -> Result<Option<(String, BlockKey, May)>, WorkloadError> {
    let now = Timestamp::now().as_second();
    let file = load(&guests_path(registry))?;
    let is_theirs = |ticket: &TicketRecord| {
        let guest = ticket.guest.as_ref();
        ticket.revoked_at.is_none()
            && guest.is_some_and(|one| one.bearer.as_deref() == Some(bearer) && one.until > now)
    };
    let Some(ticket) = file.tickets.into_iter().find(is_theirs) else {
        return Ok(None);
    };
    if ticket.used_at.is_none() {
        change(registry, &ticket.id, |ticket| {
            ticket.used_at.get_or_insert(now).to_owned()
        })?;
    }
    Ok(ticket
        .guest
        .map(|guest| (guest.subject, guest.block, guest.may)))
}

/// What those come with who were taken back.
///
/// # Errors
///
/// A store failure.
pub(crate) fn taken_back(registry: &Path) -> Result<BTreeSet<String>, WorkloadError> {
    let file = load(&guests_path(registry))?;
    let ended = file.tickets.into_iter();
    let ended = ended.filter(|ticket| ticket.revoked_at.is_some());
    Ok(ended.filter_map(|ticket| ticket.guest?.bearer).collect())
}

/// Enroll `public_key` with the ticket `id` of `guest`.
pub(super) fn enroll(
    registry: &Path,
    id: &str,
    public_key: &[u8],
    scopes: Vec<String>,
    expires_at: i64,
    guest: &Newcomer,
) -> Result<RegisteredCredential, WorkloadError> {
    // Its ticket names it first, so it is found whatever happens in between.
    comes(registry, id, &credential_id(public_key))?;
    let registered =
        WorkloadRegistry::register_guest(registry, public_key, scopes, expires_at, guest);
    if matches!(registered, Err(WorkloadError::AlreadyRegistered(_))) {
        // Somebody else enrolled it just then.
        has(registry, id, None)?;
    }
    let registered = registered?;
    came(registry, id, &registered.id)?;
    Ok(registered)
}

/// Note what is about to be enrolled with the ticket `id`.
///
/// Not what is enrolled already: that is somebody's own, and would end with the
/// guest.
fn comes(registry: &Path, id: &str, credential: &str) -> Result<(), WorkloadError> {
    let records = WorkloadRegistry::load(registry)?;
    let mut enrolled = records.credentials().iter();
    if enrolled.any(|record| record.id == credential) {
        return Err(WorkloadError::AlreadyRegistered(credential.to_owned()));
    }
    has(registry, id, Some(credential))
}

fn has(registry: &Path, id: &str, credential: Option<&str>) -> Result<(), WorkloadError> {
    change(registry, id, |ticket| {
        if let Some(guest) = &mut ticket.guest {
            guest.credential = credential.map(str::to_owned);
        }
    })
}

/// It is enrolled. If the ticket was revoked meanwhile, so is this.
fn came(registry: &Path, id: &str, credential: &str) -> Result<(), WorkloadError> {
    let file = load(&guests_path(registry))?;
    let mut all = file.tickets.iter();
    if all.any(|ticket| ticket.id == id && ticket.revoked_at.is_none()) {
        return Ok(());
    }
    WorkloadRegistry::revoke(registry, credential)?;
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
    /// The server that has the block.
    pub host: HostKey,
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
    /// Somebody took it back, which is not done while [`Self::state`] is
    /// [`GuestState::Active`].
    is_taken_back: bool,
}

/// Everybody who was invited to one block, the last a day longer than they
/// could come. Those who come in a browser have what they come with in the
/// pairing store at `tokens`.
///
/// # Errors
///
/// A store failure.
pub fn guests(registry: &Path, tokens: &Path) -> Result<Vec<Guest>, WorkloadError> {
    let tabs = guest_tabs(tokens)
        .inspect_err(|why| tracing::warn!(%why, "how far guests in a browser are can't be read"));
    read(registry, tabs.ok().as_ref())
}

/// `tabs` is `None` when the store of those in a browser can't be read.
fn read(
    registry: &Path,
    tabs: Option<&BTreeMap<String, TabState>>,
) -> Result<Vec<Guest>, WorkloadError> {
    let file = load(&guests_path(registry))?;
    if file.tickets.is_empty() {
        return Ok(Vec::new());
    }
    let records = WorkloadRegistry::load(registry)?;
    let now = Timestamp::now().as_second();
    let guests = file.tickets.into_iter().filter_map(|ticket| {
        let tab = ticket
            .guest
            .as_ref()
            .and_then(|guest| guest.bearer.as_ref());
        let state = match (tab, tabs) {
            (Some(_), None) => match state(&ticket, &records, now) {
                // A certificate still lets them in, and is to be ended.
                GuestState::Active => GuestState::Active,
                _ => may_be_in(&ticket, now),
            },
            (Some(bearer), Some(tabs)) if let Some(tab) = tabs.get(bearer) => in_a_tab(*tab),
            _ => state(&ticket, &records, now),
        };
        let until = ticket.is_over_at();
        let guest = ticket.guest?;
        Some(Guest {
            id: ticket.id,
            name: guest.subject,
            host: guest.host,
            block: guest.block,
            called: guest.called,
            may: guest.may,
            bearer: guest.bearer,
            credential: guest.credential,
            state,
            until,
            is_taken_back: ticket.revoked_at.is_some(),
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
    Ok(read(registry, Some(&BTreeMap::new()))?
        .into_iter()
        .find(starts))
}

/// They can come in, or do so now, for as long as what they have there counts.
/// When it was taken back in only one of the two files, that is to be finished.
const fn in_a_tab(tab: TabState) -> GuestState {
    match tab {
        TabState::Waits => GuestState::Invited,
        TabState::In => GuestState::Active,
        TabState::Expired => GuestState::Expired,
        TabState::Revoked => GuestState::Revoked,
    }
}

/// The same when that can't be read. They count as in, and so can be ended.
const fn may_be_in(ticket: &TicketRecord, now: i64) -> GuestState {
    if ticket.revoked_at.is_some() {
        GuestState::Revoked
    } else if ticket.is_over_at() <= now {
        GuestState::Expired
    } else {
        GuestState::Active
    }
}

/// Whoever has a credential that lets them in is active, also when their ticket
/// was revoked and the credential could not be.
fn state(ticket: &TicketRecord, records: &WorkloadRegistry, now: i64) -> GuestState {
    let credential = ticket.guest.as_ref();
    let credential = credential.and_then(|guest| guest.credential.as_ref());
    let record = credential.and_then(|id| {
        let mut all = records.credentials().iter();
        all.find(|record| record.id == *id)
    });
    let is_revoked = record.is_some_and(|record| record.revoked_at.is_some());
    let comes_in = credential.is_some_and(|id| records.lookup(id).is_some());
    if comes_in {
        GuestState::Active
    } else if ticket.revoked_at.is_some() || is_revoked {
        GuestState::Revoked
    } else if ticket.used_at.is_some() || ticket.expires_at <= now {
        GuestState::Expired
    } else {
        GuestState::Invited
    }
}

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

pub(super) fn end_entry(registry: &Path, id: &str, now: i64) -> Result<bool, WorkloadError> {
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

#[cfg(test)]
mod tests;
