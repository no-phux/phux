//! Methods, and the one every creator may offer: telling a block something.

use std::fmt;

use phux_core::OperationId;
use phux_core::block::{Alias, Attribution, BlockKey, Opaque, Outcome};
use phux_protocol::kinds::Verb;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::declare::{Effect, MethodSpec, Need, Repeat};
use super::tag::Tag;
use super::values::Refused;

/// One use of a method.
///
/// Reads and calls are different requests on the way to core, which checks
/// the declared effect; by the time a creator sees one that is settled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    /// The method.
    pub method: Tag,
    /// Its arguments.
    #[serde(with = "super::text::opaque")]
    pub args: Opaque,
    /// The block that they name, for a method that declared one
    /// ([`super::MethodSpec::names`]). Core found it and checked that whoever
    /// asks may do there what was declared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<NamedBlock>,
    /// Who asks, filled in by core. A creator that serves several people
    /// checks this one's rights on its own side, on every call: permission in
    /// core is not permission there.
    pub from: Attribution,
    /// Names this call. Absent on a read. A repeat of a method declared
    /// [`Repeat::Once`] gets the first answer and does nothing more. A
    /// creator remembers it for [`REMEMBER_MS`].
    #[serde(default)]
    pub operation: Option<OperationId>,
    /// How long core will wait.
    pub within_ms: u32,
}

/// A block that somebody named and may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedBlock {
    /// Its key.
    pub block: BlockKey,
    /// Its short name (`@7`), which is also where its mail goes.
    pub alias: Alias,
}

/// Why a call has no result. The three are different promises about what
/// happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "snake_case")]
pub enum CallFailed {
    /// Nothing was done.
    #[error("refused: {why}")]
    Refused {
        /// Why.
        why: String,
    },
    /// It was tried and did not work.
    #[error("failed: {why}")]
    Failed {
        /// Why.
        why: String,
    },
    /// It may have been done. Core never repeats it by itself.
    #[error("nobody knows whether it happened: {why}")]
    Unknown {
        /// Why.
        why: String,
    },
}

impl From<Refused> for CallFailed {
    fn from(refused: Refused) -> Self {
        Self::Refused { why: refused.why }
    }
}

/// Why a run did not start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[error("did not start ({stage}): {why}")]
pub struct StartFailed {
    /// The creator's word for how far it got.
    pub stage: String,
    /// The OS error, when there is one.
    #[serde(default)]
    pub errno: Option<i32>,
    /// Why, for a person. Never holds options or environment values.
    pub why: String,
}

impl StartFailed {
    /// How the run ended, for its record.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        Outcome::NotStarted {
            stage: self.stage.clone(),
            errno: self.errno,
        }
    }
}

/// How long a creator remembers a finished operation, and what became of it:
/// 24 hours. Core never sends one again later than that.
pub const REMEMBER_MS: u64 = 24 * 60 * 60 * 1000;

/// The name of the method that tells a block something.
pub const TELL: &str = "phux.tell/1";

/// The format of its arguments: a [`Tell`] as JSON.
pub const TELL_FORMAT: &str = "phux.tell/1";

/// The format of its result: a [`TellResult`] as JSON.
pub const TOLD_FORMAT: &str = "phux.told/1";

/// Most bytes in [`Tell::text`]. A longer one is refused, never cut.
pub const MAX_TELL_BYTES: usize = 64 * 1024;

/// Something said to whatever a block runs. Who says it is [`Call::from`].
/// Printing one shows its size and never its text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tell {
    /// What.
    pub text: String,
    /// What to do when it is busy.
    #[serde(default)]
    pub when_busy: WhenBusy,
}

impl fmt::Debug for Tell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tell({} bytes, {:?})", self.text.len(), self.when_busy)
    }
}

/// What to do with a message for something busy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenBusy {
    /// Keep it for afterwards.
    #[default]
    Queue,
    /// Change what it is doing now.
    Steer,
    /// Refuse it.
    Refuse,
}

/// What became of a message that was taken. Queued is not delivered, and
/// delivered is not understood.
///
/// One that was not taken has no result: like any other call it failed
/// ([`CallFailed`]), refused with a reason, or with nobody knowing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TellResult {
    /// It was handed over.
    Accepted,
    /// It waits.
    Queued,
    /// It was typed at a prompt, because nothing better was there to take it.
    Typed,
}

/// The declaration of [`TELL`], for a creator that offers it.
///
/// # Errors
///
/// Never for this build's own names.
pub fn tell_spec() -> Result<MethodSpec, phux_core::block::NameError> {
    Ok(MethodSpec {
        name: Tag::new(TELL)?,
        effect: Effect::Write,
        need: Need::of(&[Verb::Input]),
        drives: false,
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Once,
        timeout_ms: 30_000,
    })
}
