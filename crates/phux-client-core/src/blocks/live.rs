//! What is true of a block now and is stored nowhere: its status, its open
//! questions, who sizes it and who may type into it.
//!
//! The JSON of each is what the server sends, so an adapter can read them
//! straight from it. A choice this build does not know is kept as [`Open`];
//! a field it does not know is dropped, because a client never sends any of
//! this back.

use phux_core::Stamp;
use phux_core::block::{Attribution, Open};
use serde::{Deserialize, Serialize};

use super::ask::Ask;

/// All of it, for one block. The default is what a new block starts with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Live {
    /// Why it can't be used now, if it can't.
    pub down: Option<Down>,
    /// What its creator last said about it.
    pub status: Option<Status>,
    /// Who sizes it. Absent when it has no size.
    pub size: Option<SizeOwner>,
    /// Who alone may type into it.
    pub lease: Option<InputLease>,
    /// Its open questions, in the order they were asked.
    pub asks: Vec<Ask>,
    /// When it last finished what it was asked, whoever looked. The server
    /// decides what counts, so that every client says it of the same moment.
    pub finished: Option<Stamp>,
    /// Who typed into it last.
    pub typed: Option<LastTyped>,
    /// What happened in it since this person last looked at it, on any of
    /// their devices ([`super::Port::showing`]).
    pub unseen: Option<Unseen>,
}

/// Something that happened in a block and this person has not seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unseen {
    /// What: the strongest of what happened.
    pub what: Open<Happened>,
    /// When it did.
    pub since: Stamp,
}

/// What can happen in a block while nobody looks, the weakest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Happened {
    /// It wrote something.
    Output,
    /// It rang.
    Bell,
    /// It finished what it was asked.
    Finished,
}

impl Live {
    /// Whether it finished and this person has not looked since.
    #[must_use]
    pub fn finished_unseen(&self) -> bool {
        let what = self.unseen.as_ref().map(|unseen| &unseen.what);
        what == Some(&Open::Known(Happened::Finished))
    }

    /// Whether it waits for a person: it says so, or a question is open.
    #[must_use]
    pub fn needs_you(&self) -> bool {
        let says = self.status.as_ref().map(|status| &status.activity);
        !self.asks.is_empty() || says == Some(&Open::Known(Activity::NeedsYou))
    }
}

/// Why a block can't be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Down {
    /// Why.
    pub why: Open<DownWhy>,
    /// What to tell a person, such as which program to open.
    pub note: Option<String>,
    /// When it is tried again.
    pub again: Option<Stamp>,
}

/// Why something is down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownWhy {
    /// Nothing by that creator's name is known there.
    NotInstalled,
    /// Its creator is not connected.
    CreatorAway,
    /// Its creator fell too far behind.
    Overloaded,
    /// Its host can't be reached.
    HostUnreachable,
}

/// The small common set every list can show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// What it calls itself now.
    pub title: Option<String>,
    /// What it is doing.
    #[serde(default = "unknown")]
    pub activity: Open<Activity>,
    /// The directory it is in.
    pub directory: Option<String>,
    /// How far along it is.
    pub progress: Option<Progress>,
    /// One plain line.
    pub note: Option<String>,
    /// More about it, as its creator writes that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

const fn unknown() -> Open<Activity> {
    Open::Known(Activity::Unknown)
}

/// What a block is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// Nobody said.
    Unknown,
    /// Waiting for something to do.
    Idle,
    /// Working.
    Working,
    /// Waiting for a person.
    NeedsYou,
    /// Finished what it was asked.
    Done,
}

/// How far along something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Progress {
    /// Steps done.
    pub done: u32,
    /// Steps in all, when known.
    pub total: Option<u32>,
}

/// How large a block is drawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    /// Across.
    pub width: u32,
    /// Down.
    pub height: u32,
    /// In what.
    pub unit: Open<SizeUnit>,
    /// One cell's width and height in pixels, when known.
    pub cell: Option<(u16, u16)>,
}

/// What a size counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeUnit {
    /// It has no size.
    None,
    /// Character cells.
    Cells,
    /// Pixels.
    Pixels,
}

/// A connected client. The number is only good while it is connected.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ClientRef {
    /// Its number.
    pub id: u32,
    /// The name it gave.
    pub name: String,
}

/// The client that typed into a block last. It may have left since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastTyped {
    /// The client.
    pub client: ClientRef,
    /// The device it says it runs on.
    pub platform: Option<String>,
    /// Whether it came over a network or ssh.
    pub remote: bool,
}

/// Who decides how large a block is drawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeOwner {
    /// The size now. Kept when nobody is left.
    pub size: Size,
    /// Whose size it is. Absent: nobody shows it.
    pub owner: Option<ClientRef>,
    /// Whether typing elsewhere leaves the owner in place.
    pub pinned: bool,
    /// Who is next, in order.
    pub waiting: Vec<ClientRef>,
}

/// The only client that may type into a block now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputLease {
    /// That client.
    pub holder: ClientRef,
    /// Who it types for.
    pub by: Attribution,
    /// When it lapses unless taken again.
    pub until: Option<Stamp>,
}

/// Who holds something only one client can.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder<'a> {
    /// Nobody.
    Nobody,
    /// This client.
    Us,
    /// Another one, which may be another window of the same app.
    Other(&'a ClientRef),
}

impl Live {
    /// Who sizes the block. `us` is [`super::Port::client`].
    #[must_use]
    pub fn sized_by(&self, us: Option<u32>) -> Holder<'_> {
        holder(self.size.as_ref().and_then(|size| size.owner.as_ref()), us)
    }

    /// Who alone may type into the block. Nobody: anyone allowed to may.
    #[must_use]
    pub fn typed_by(&self, us: Option<u32>) -> Holder<'_> {
        holder(self.lease.as_ref().map(|lease| &lease.holder), us)
    }
}

fn holder(who: Option<&ClientRef>, us: Option<u32>) -> Holder<'_> {
    match who {
        None => Holder::Nobody,
        Some(who) if us == Some(who.id) => Holder::Us,
        Some(who) => Holder::Other(who),
    }
}
