//! What the creator of agents' sessions calls things, for its clients and
//! itself. As in [`super::terminal`], none of this is in protocol 2: to it
//! these are a creator's own names and bytes.
//!
//! A session is the log that whatever runs an agent keeps of what it does. It
//! is a block of its own, without a view, and lives and dies with the block
//! that the agent runs in, of whatever kind that is.

use serde::{Deserialize, Serialize};

use super::Activity;
use super::talk::Offer;
use super::terminal::Asked;

/// The creator.
pub const CREATOR: &str = "phux.agent";
/// Its flavor.
pub const SESSION: &str = "session";
/// How its options are written: [`About`] as JSON.
pub const OPTIONS: &str = "agent.session/1";
/// The method that adds records, all or none. It is asked [`RECORDS`] and
/// answers an [`Added`] in [`ADDED`].
pub const ADD: &str = "add";
/// Records of `AgentEventsJsonlV1`: a JSON object in each line.
pub const RECORDS: &str = "agent.records/1";
/// How an [`Added`] is written: JSON.
pub const ADDED: &str = "agent.added/1";
/// The method that reads them. It is asked a [`Read`] in [`READ_ARGS`] and
/// answers a [`Page`] in [`PAGE`].
pub const READ: &str = "read";
/// How a [`Read`] is written: JSON.
pub const READ_ARGS: &str = "agent.read/1";
/// How a [`Page`] is written: JSON.
pub const PAGE: &str = "agent.page/1";
/// The event of one record. Its body is that record in [`RECORDS`], as it is
/// kept. After a hole in their numbers, [`READ`] has what is missing.
pub const RECORDED: &str = "recorded";

/// Whose session it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    /// What runs the agent, as `claude`.
    pub provider: String,
    /// The id that has there, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_id: Option<String>,
}

/// The `detail` of a session's status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    /// Whose session it is.
    #[serde(flatten)]
    pub about: About,
    /// What its records say that the agent does.
    #[serde(default)]
    pub activity: Activity,
    /// It said that it is over. Nothing is added any more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub over: bool,
    /// Whether it can be talked with without its terminal. Said for the newest
    /// session of a block alone, and left out where that can't be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub talk: Option<Offer>,
}

/// What became of the records that were added.
///
/// The server tells the block that the agent runs in what they say, where that
/// has the method [`super::terminal::REPORT`], and whoever added them asks there
/// what they ask, with [`super::terminal::ASK`]. The session itself says it in
/// its [`Detail`] only: as its own activity it would call a person twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    /// The number of the last. The first of a session is 1, and none is left
    /// out.
    pub seq: u64,
    /// When, in milliseconds since 1970.
    pub ts_ms: u64,
    /// What it asks a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<Asked>,
}

/// Which records to read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Read {
    /// Those after this number. Without it, the oldest that are kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// No more than the last so many.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tail: Option<u64>,
}

/// Some records, the oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// Whose session it is.
    pub about: About,
    /// The number before the first of them, or of the last there is when
    /// there are none.
    pub before: u64,
    /// They, as they were added, with their `seq` and `ts_ms`. When the first
    /// is not the one after [`Read::after`], those between are no longer kept.
    pub records: Vec<serde_json::Value>,
    /// There are more after them.
    #[serde(default)]
    pub more: bool,
}
