//! Input to a block, for every creator and, faster, for a linked one.

use std::fmt;
use std::sync::Arc;

use phux_core::OperationId;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use super::tag::{Body, Tag};

/// One piece of input. Printing one shows its size and never its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Input {
    /// Which of the flavor's input formats it is in.
    pub format: Tag,
    /// The input.
    pub body: Body,
    /// What the sender says it is.
    pub act: InputAct,
    /// Names it. The creator then says what became of it.
    #[serde(default)]
    pub operation: Option<OperationId>,
    /// Take it only if nobody has typed for this long. Otherwise it is
    /// [`InputVerdict::NotTaken`].
    #[serde(default)]
    pub quiet_ms: Option<u32>,
    /// Take it only while the program of this name reads there, after any wait
    /// for quiet and right before it is delivered. Otherwise it is
    /// [`InputVerdict::NoReader`]. Only a flavor that
    /// [knows its reader](super::Flavor::knows_reader) is sent one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_reader: Option<String>,
}

/// What a piece of input is, which decides whether someone is typing and who
/// sets the size. An unknown word is [`Self::Typed`]: a client can't hide
/// typing behind a word of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputAct {
    /// Pasted by a person.
    Pasted,
    /// A pointer moved or clicked.
    Pointer,
    /// The viewer came or went.
    Focus,
    /// Sent by a program.
    Program,
    /// Typed by a person.
    #[serde(other)]
    Typed,
}

/// What became of a piece of input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputVerdict {
    /// All of it was delivered.
    Taken,
    /// None of it was, and trying again changes nothing.
    Refused {
        /// Why.
        why: String,
    },
    /// None of it was: there was no room, or nobody to give it to. It may be
    /// sent again.
    NotTaken,
    /// None of it was: the program it was for does not read there now.
    NoReader {
        /// The program that it was for.
        name: String,
    },
    /// Some of it may have been. It is never sent again.
    Unknown,
}

/// What a creator reads in a piece of input. It wins over what the sender
/// said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InputClass {
    /// What it is.
    pub act: InputAct,
    /// What it does to a line someone is typing.
    pub line: Line,
}

/// What a piece of input does to the line being typed. While one is open,
/// input that asked for quiet waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Line {
    /// Starts one, or adds to it.
    Opens,
    /// Sends or abandons it.
    Closes,
    /// Leaves it as it was.
    Keeps,
}

/// The way in for a creator linked into the server whose blocks are typed
/// into. It adds no thread, no allocation and no task to a plain key.
///
/// Core holds its state lock from its last permission check until
/// [`Self::try_inline`] or [`Self::submit`] returns, so revoked input can't
/// land. Neither may wait, and neither may call into core.
pub trait FastInput: Send + Sync + fmt::Debug {
    /// What `input` is, for input that never goes inline. A key that does is
    /// classified by [`Self::try_inline`], so it is read once.
    fn classify(&self, input: &Input) -> InputClass;

    /// Say what `input` is, and deliver it on this thread, now, or leave it
    /// alone.
    ///
    /// Both in one call, because both need the input read and a plain key is
    /// read once. Read it in place: copying its text would allocate for
    /// every key.
    fn try_inline(&self, input: &Input) -> (InputClass, Inline);

    /// Close the inline way until the guard is dropped. Core takes one before
    /// it queues a key, so a later key can't pass it. `None` when there is
    /// no inline way to close.
    fn arm_lane(&self) -> Option<LaneGuard>;

    /// An encoder for the thread that asks. It stays on that thread.
    ///
    /// # Errors
    ///
    /// [`InputError`] when one can't be made.
    fn encoder(&self) -> Result<Box<dyn InputEncoder>, InputError>;

    /// The run's credits. Core takes one for each request it queues.
    fn credits(&self) -> Credits;

    /// Queue encoded input behind what is already queued.
    ///
    /// # Errors
    ///
    /// [`NotQueued`] gives the request back whole.
    fn submit(&self, request: Encoded) -> Result<(), NotQueued>;
}

/// What [`FastInput::try_inline`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    /// Delivered it.
    Wrote,
    /// Settled it in some other way, so it must not be queued. What became of
    /// it is not a guess: a write that failed half way is
    /// [`InputVerdict::Unknown`], one refused before it began is
    /// [`InputVerdict::Refused`].
    Handled(InputVerdict),
    /// Nothing. Queue it.
    Busy,
}

/// Turns input into what the creator delivers. It may keep state and is not
/// `Send`.
pub trait InputEncoder: fmt::Debug {
    /// Whether its run is over, so another one is needed.
    fn is_closed(&self) -> bool;

    /// Encode one piece. `None` when it has no effect.
    ///
    /// # Errors
    ///
    /// [`InputError`] when it can't be encoded.
    fn prepare(&mut self, input: &Input) -> Result<Option<Prepared>, InputError>;

    /// Encode several as one: all of it against one state, or none of it.
    ///
    /// # Errors
    ///
    /// [`InputError`] when any of it can't be encoded or the whole is over
    /// `max_bytes`.
    fn prepare_batch(&mut self, inputs: &[Input], max_bytes: usize)
    -> Result<Prepared, InputError>;
}

/// Why input was not encoded. None of it was delivered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InputError {
    /// It could do more than it seems to, such as run a pasted command.
    #[error("unsafe paste")]
    Unsafe,
    /// It is over the limit.
    #[error("encoded input is over its limit")]
    TooLarge,
    /// Another reason, without any of the input.
    #[error("{0}")]
    Other(String),
}

/// Input encoded for one run and no other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// The bytes.
    pub body: Body,
    /// Whether an echo is expected, so the time to it may be measured.
    pub echoes: bool,
}

/// Encoded input on its way, with everything that must be let go when it
/// arrives or is dropped.
#[derive(Debug)]
pub struct Encoded {
    /// The input.
    pub input: Prepared,
    /// Told what became of it.
    pub receipt: Option<Receipt>,
    /// Its credit.
    pub credit: Option<Credit>,
    /// Keeps the inline way closed until it is counted as queued.
    pub ahead: Option<LaneGuard>,
}

impl From<Prepared> for Encoded {
    fn from(input: Prepared) -> Self {
        Self {
            input,
            receipt: None,
            credit: None,
            ahead: None,
        }
    }
}

/// A request that was not queued, given back so its owner decides in which
/// order to let go of what it holds.
#[derive(Debug)]
pub enum NotQueued {
    /// There is no room.
    Full(Encoded),
    /// The run is over.
    Closed(Encoded),
}

/// Keeps the inline way closed until dropped.
pub struct LaneGuard(#[expect(dead_code, reason = "held for its drop")] Box<dyn Send>);

impl LaneGuard {
    /// Drop `guard` to open the way again.
    pub fn new(guard: impl Send + 'static) -> Self {
        Self(Box::new(guard))
    }
}

impl fmt::Debug for LaneGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LaneGuard")
    }
}

/// Told once what became of a request. Dropped untold, it says
/// [`InputVerdict::Unknown`].
pub struct Receipt(Option<Box<dyn FnOnce(InputVerdict) + Send>>);

impl Receipt {
    /// Tell `notify`.
    pub fn new(notify: impl FnOnce(InputVerdict) + Send + 'static) -> Self {
        Self(Some(Box::new(notify)))
    }

    /// Say what became of it.
    pub fn say(mut self, verdict: InputVerdict) {
        if let Some(notify) = self.0.take() {
            notify(verdict);
        }
    }
}

impl Drop for Receipt {
    fn drop(&mut self) {
        if let Some(notify) = self.0.take() {
            notify(InputVerdict::Unknown);
        }
    }
}

impl fmt::Debug for Receipt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Receipt")
            .field("told", &self.0.is_none())
            .finish()
    }
}

/// How many requests may be on their way to one run. Clones share it.
#[derive(Debug, Clone)]
pub struct Credits(Arc<Semaphore>);

impl Credits {
    /// `count` credits.
    #[must_use]
    pub fn new(count: usize) -> Self {
        Self(Arc::new(Semaphore::new(count)))
    }

    /// One, if any is free now.
    #[must_use]
    pub fn try_take(&self) -> Option<Credit> {
        self.0.try_acquire().ok()?.forget();
        Some(Credit(self.clone()))
    }

    /// One, waiting for it.
    pub async fn take(&self) -> Credit {
        // Nothing closes it, so there is always a permit in the end.
        if let Ok(permit) = self.0.acquire().await {
            permit.forget();
        }
        Credit(self.clone())
    }

    /// How many are free now.
    #[must_use]
    pub fn free(&self) -> usize {
        self.0.available_permits()
    }
}

/// One credit, given back when dropped.
#[derive(Debug)]
pub struct Credit(Credits);

impl Credit {
    /// Whether it came from `credits`.
    #[must_use]
    pub fn is_from(&self, credits: &Credits) -> bool {
        Arc::ptr_eq(&self.0.0, &credits.0)
    }
}

impl Drop for Credit {
    fn drop(&mut self) {
        self.0.0.add_permits(1);
    }
}

/// One run's fast way in. Core keeps the one it was given when the run
/// started and compares it before it delivers what was encoded for it.
#[derive(Debug, Clone)]
pub struct FastPort(Arc<dyn FastInput>);

impl FastPort {
    /// A new run's.
    pub fn new(input: impl FastInput + 'static) -> Self {
        Self(Arc::new(input))
    }

    /// Whether both lead to the same run.
    #[must_use]
    pub fn same_run(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::ops::Deref for FastPort {
    type Target = dyn FastInput;

    fn deref(&self) -> &Self::Target {
        self.0.as_ref()
    }
}
