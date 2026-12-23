//! [`Facts`]: the little phux must know about a block to apply its rules.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a creator declared about a flavor, saved on each block so the rules
/// still work while the creator is away.
///
/// The server fills it from the registered creator; a client never can. A
/// new entry is a change to the protocol, so the list stays short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts, each its own rule"
)]
pub struct Facts {
    /// Whether a tab may hold it.
    pub placeable: bool,
    /// Whether it exists only bound to another block.
    pub needs_binding: bool,
    /// Whether another block may be bound to it.
    pub can_be_bound_to: bool,
    /// Whether it can be started again after it ended.
    pub can_run_again: bool,
    /// Whether there is anything to type into, so an input lease makes
    /// sense.
    pub controllable: bool,
    /// What a missing creator or a server restart means for a running one.
    pub ends_with: EndsWith,
    /// Whether a running one stops an idle server from exiting.
    pub holds_server: bool,
    /// Whether it can be told things and can ask, as an agent can. This is
    /// what a list of agents goes by. Absent from an older build, and false.
    #[serde(default)]
    pub converses: bool,
}

impl Facts {
    /// What is assumed about a block whose creator nobody here has seen: it
    /// may be placed, and nothing else is safe to do with it.
    pub const UNSEEN: Self = Self {
        placeable: true,
        needs_binding: false,
        can_be_bound_to: false,
        can_run_again: false,
        controllable: false,
        ends_with: EndsWith::Itself,
        holds_server: false,
        converses: false,
    };
}

/// What a missing creator or a server restart means for a running block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EndsWith {
    /// It runs in the server's hands. After a restart, its process is
    /// checked.
    Server,
    /// It ends when its creator's process does.
    Creator,
    /// It lives elsewhere. After a restart it stays running until its
    /// creator reports.
    Itself,
}
