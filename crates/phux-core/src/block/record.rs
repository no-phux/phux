//! [`Block`]: one thing made by a creator.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::facts::Facts;
use super::ids::{Alias, BlockRef, HostKey};
use super::names::{ExternalId, FlavorRef, TagName};
use super::open::{Extra, Kept, Opaque, Open};
use super::party::{ActsFor, Attribution, Reach};
use super::run::Run;
use crate::activation::Stamp;
use crate::keys::{BlockKey, Revision, SessionKey, TabKey};

/// Most bytes in [`Payload::options`].
pub const MAX_OPTIONS_BYTES: usize = 256 * 1024;

/// Most bytes in [`Payload::saved`].
pub const MAX_SAVED_BYTES: usize = 1024 * 1024;

/// Most blocks from one to the last it is bound to in the end, both counted.
/// Keeps following a binding cheap, whoever made the blocks.
pub const MAX_BOUND_DEPTH: usize = 64;

/// Most tags on one block. More than that, and finding them stops being cheap.
pub const MAX_TAGS: usize = 32;

/// Feature names this build understands in a row's `needs`.
const KNOWN_NEEDS: &[&str] = &[];

/// The names in a row's `needs` this build does not know. A row with any may
/// be shown and closed, but not otherwise changed.
pub fn unknown_needs(needs: &BTreeSet<String>) -> impl Iterator<Item = &str> {
    needs
        .iter()
        .map(String::as_str)
        .filter(|need| !KNOWN_NEEDS.contains(need))
}

/// One thing made by a creator, as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    /// Names it forever.
    pub key: BlockKey,
    /// Its short number on this host.
    pub alias: Alias,
    /// The session it belongs to.
    pub session: SessionKey,
    /// Where it runs. A block on another host is still a member here.
    pub home: Home,
    /// Whether it already existed on its own host when it was shown here.
    /// Closing its spot then only takes it off this host's screens; a block
    /// opened from here ends. Never set on a block of this host. One that is
    /// [`Home::Unmatched`] counts as borrowed, set or not: nothing safe can
    /// be sent to its host.
    #[serde(default)]
    pub borrowed: bool,
    /// What its creator declared.
    pub facts: Kept<Facts>,
    /// The creator and preset that made it.
    pub made_by: Kept<FlavorRef>,
    /// Its name, if someone gave it one.
    pub name: Option<String>,
    /// Tags people and programs find it by. Empty is left out. At most
    /// [`MAX_TAGS`].
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub tags: BTreeSet<TagName>,
    /// What a person hears of it, whoever made it. Left out while nobody
    /// changed it.
    #[serde(default, skip_serializing_if = "Notices::are_on")]
    pub notices: Open<Notices>,
    /// Set exactly when no tab holds it. Where it *is* placed is written
    /// only in the tab, so the two can't disagree
    /// ([`super::Model::place`]).
    pub detached: Option<Kept<Detached>>,
    /// Lives and dies with that block. Same host, same session. This is the
    /// only link between lifetimes.
    /// At most [`MAX_BOUND_DEPTH`] deep.
    pub bound_to: Option<BlockKey>,
    /// The block it can be seen running in. A relation only: it decides
    /// nothing about lifetime or permission, and may name a block that is
    /// gone.
    pub runs_in: Option<BlockRef>,
    /// Who opened it. Never changes.
    pub started_by: Kept<Attribution>,
    /// What someone other than its creator decided. The creator announcing it
    /// again does not change that.
    #[serde(default)]
    pub chosen: Kept<Chosen>,
    /// Whose work it is doing.
    pub acts_for: Open<ActsFor>,
    /// Who may see that it exists.
    pub reach: Reach,
    /// When it was made.
    pub created: Stamp,
    /// What happens to the record when its run ends.
    pub on_end: OnEnd,
    /// The current run, or the last one.
    pub run: Option<Kept<Run>>,
    /// The creator's own id for it, unique per creator. Makes announcing
    /// the same thing twice harmless.
    pub external: Option<ExternalId>,
    /// Feature names a build must know to change this row
    /// ([`unknown_needs`]).
    #[serde(default)]
    pub needs: BTreeSet<String>,
    /// Bumps on every committed change to this record.
    pub revision: Revision,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// What a person hears of a block. What it does and asks is not changed by
/// that, and an approval that waits for the person is always told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Notices {
    /// As the person's settings say.
    #[default]
    On,
    /// It is marked and counted, and nothing more: no toast, no sound and no
    /// notice of the system.
    UnreadOnly,
    /// Not even counted.
    Off,
}

impl Notices {
    pub(super) fn are_on(of: &Open<Self>) -> bool {
        *of == Open::Known(Self::On)
    }
}

impl Block {
    /// Whether a person may be told of it by a toast, a sound or a notice of
    /// the system. A word of a newer build doesn't silence it.
    #[must_use]
    pub const fn is_told(&self) -> bool {
        !matches!(
            self.notices,
            Open::Known(Notices::UnreadOnly | Notices::Off)
        )
    }

    /// Whether it is among what a person sees marked and counted.
    #[must_use]
    pub const fn is_counted(&self) -> bool {
        !matches!(self.notices, Open::Known(Notices::Off))
    }
}

/// Which of the things a creator says about a block someone else decided.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Chosen {
    /// Its name.
    #[serde(default)]
    pub name: bool,
    /// Who may see it.
    #[serde(default)]
    pub reach: bool,
}

/// Where a block runs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Home {
    /// On this host.
    Here,
    /// On another host.
    On(HostKey),
    /// A 1.x remote entry. Its number may now mean another block, so it is
    /// never matched automatically. A person reconnects or removes it.
    Unmatched {
        /// The 1.x host name.
        host_name: String,
        /// The number it had there.
        old_id: u32,
    },
}

/// What happens to a block's record when its run ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnEnd {
    /// The record goes too.
    Remove,
    /// The record stays with its outcome.
    Keep,
}

/// What a creator stored for a block. Kept in its own table and handed only
/// to the creator; [`Block`] never carries it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    /// How to start it: at most [`MAX_OPTIONS_BYTES`].
    pub options: Opaque,
    /// What it saved: at most [`MAX_SAVED_BYTES`].
    pub saved: Option<Opaque>,
}

/// Where a block is, as every reader sees it. Worked out by
/// [`super::Model::place`], never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// In exactly one stack of this tab.
    Tab(TabKey),
    /// In no tab.
    Detached(Detached),
}

/// Why no tab holds a block, and since when.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Detached {
    /// Why.
    pub why: Open<Why>,
    /// Since when.
    pub since: Stamp,
}

/// Why no tab holds a block.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Opened without a place.
    NotPlaced,
    /// Someone took it off screen.
    Hidden,
    /// Its flavor has nothing to show.
    NoView,
    /// Drawn inside another block's spot.
    ShownWith {
        /// That block.
        block: BlockKey,
    },
    /// A floating block owned by one client. It closes with that client.
    Popup {
        /// The client.
        client: String,
    },
    /// Opened from another host, which holds its place.
    ShownOn {
        /// That host.
        host: HostKey,
    },
}
