//! What a request asks to make, and where.

use serde::{Deserialize, Serialize};

use crate::block::facts::Facts;
use crate::block::ids::BlockRef;
use crate::block::layout::{LayoutNode, Share, Side};
use crate::block::names::{ExternalId, FlavorRef};
use crate::block::party::{Attribution, Reach, Role};
use crate::block::record::{Notices, OnEnd, Why};
use crate::keys::{BlockKey, SessionKey, TabKey};

/// Where to put a block. A share left out is [`Share::HALF`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceAt {
    /// In a tab of its own.
    NewTab {
        /// The session.
        session: SessionKey,
        /// Where in its order; the end if left out.
        index: Option<u16>,
        /// The tab's name.
        name: Option<String>,
    },
    /// Beside another block's whole spot, that block's stack included.
    Beside {
        /// That block, in front of its stack or not.
        block: BlockKey,
        /// Which side of it.
        side: Side,
        /// The new divider: the left or upper side's part, whichever side
        /// the new block is on ([`Share::rest`] turns one into the other).
        share: Option<Share>,
    },
    /// Behind another block, sharing its spot.
    Stack {
        /// That block.
        with: BlockKey,
    },
    /// Along a whole side of a tab, beside everything in it.
    Edge {
        /// The tab.
        tab: TabKey,
        /// Which side of it.
        side: Side,
        /// The new divider, as in [`Self::Beside`].
        share: Option<Share>,
    },
    /// Exactly where a block that could not be matched is
    /// ([`super::super::Home::Unmatched`]), whose record goes: the same spot, or the
    /// same reason for having none. Refused for any other block: nothing else
    /// gives up its place to a new one.
    InsteadOf {
        /// That block.
        block: BlockKey,
    },
    /// In no tab.
    Detached {
        /// The session.
        session: SessionKey,
        /// Why.
        why: Why,
    },
}

/// A block to make, as its opener describes it. What only the server can
/// say about it is [`Filled`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewBlock {
    /// Exactly this key, because another host already chose it: a host link
    /// passes on a new block, or one that exists there is shown here. Absent
    /// everywhere else.
    pub key: Option<BlockKey>,
    /// The creator and preset.
    pub made_by: FlavorRef,
    /// Its name.
    pub name: Option<String>,
    /// SHA-256 of the options' bytes, exactly as the creator gave them. Never
    /// of JSON written again: the order of its members is up to the build,
    /// and a retry with another digest is another request. The options travel beside the command, so
    /// receipts never hold secrets and core never has to redact them.
    #[serde(with = "crate::block::digest")]
    pub options_digest: [u8; 32],
    /// What happens to the record when its run ends.
    pub on_end: OnEnd,
    /// The block it lives and dies with.
    pub bound_to: Option<BlockKey>,
    /// The block it can be seen running in.
    pub runs_in: Option<BlockRef>,
    /// Whose work it does. Absent: whoever the caller acts for, else the
    /// caller, or unknown where that would have the block work for itself.
    pub acts_for: Option<Role>,
    /// The block it counts as started by, if that is not the caller. Kept as
    /// [`super::super::Block::started_by`], as something that was only said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Parent>,
    /// Who may see that it exists.
    pub reach: Reach,
    /// The creator's own id for it. A creator's announcement needs one: it is
    /// what makes announcing the same thing twice harmless.
    pub external: Option<ExternalId>,
    /// Only show it here; nothing is started ([`super::super::Block::borrowed`]).
    /// Needs a key and another host.
    pub borrow: bool,
    /// Whether it starts now.
    pub start: StartNow,
    /// What a person hears of it from its first moment. Absent: what its
    /// session says. Given, it takes the right to organize the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notices: Option<Notices>,
}

/// What only the server can say about a new block. It goes to `apply` beside
/// the request, one for each [`NewBlock`] in it, in the order the request
/// lists them.
///
/// No caller sends it, so it has no serialized form, and a retry that finds
/// different ones is still the same request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filled {
    /// What the registered creator declared for the flavor, or
    /// [`Facts::UNSEEN`].
    pub facts: Facts,
    /// The caller; for a block its creator announces, whoever the creator
    /// says, with [`super::super::Evidence::Vouched`].
    pub started_by: Attribution,
}

/// What a new block counts as started by, where its opener says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Parent {
    /// No block, though one may be asking.
    Nobody,
    /// This block, of the same host.
    Block(BlockKey),
}

/// Whether a new block starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartNow {
    /// Start it.
    Yes,
    /// Saved but not started, as a restore does.
    Later,
    /// It is already running; its creator is announcing it.
    AlreadyRunning,
}

/// A tab to make, with everything in it.
///
/// A block can be bound only to one that already has a key, so a bound pair
/// takes two requests: the parent, then the block bound to it. A store that
/// writes whole records, such as a migration, goes through
/// [`super::super::Model::load`] instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTab {
    /// Its name.
    pub name: Option<String>,
    /// Whether it starts locked.
    pub locked: bool,
    /// Its blocks.
    pub layout: LayoutNode<NewStack>,
}

/// A stack to make. Refused when it is empty or its front is past its last
/// block, as a [`super::super::Stack`] is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewStack {
    /// Its blocks, in strip order.
    pub blocks: Vec<NewBlock>,
    /// The index of the one in front.
    pub front: u16,
}
