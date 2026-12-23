//! The contract between core and whatever makes a block.
//!
//! A creator makes blocks and knows what they are. Core places them, names
//! them, checks who may touch them and carries their output, and reads none
//! of it. This is everything the two may say to each other, in two forms
//! with one meaning:
//!
//! - [`Creator`] and [`BlockIo`], for a creator linked into the server. Core
//!   hands it a [`BlockPort`] for each run and a [`CreatorPort`] for itself.
//! - [`ToCreator`] and [`ToCore`], for a program of its own.
//!
//! # What a creator can rely on
//!
//! - The block is already committed, with its place, when it is asked to
//!   start one.
//! - A run it lost touch with is not over. It registers again, gets a new
//!   [`CreatorGeneration`](phux_core::block::CreatorGeneration), and takes
//!   back what it still holds.
//! - Who asks is filled in by core and never by a client.
//!
//! An author of a program of its own starts at `docs/creators.md`.
//!
//! # What core relies on
//!
//! - One start per run, one end per run, and nothing after the end.
//! - The same [`ExternalId`](phux_core::block::ExternalId) always means the
//!   same thing on the creator's side, also after core has forgotten it.
//! - Only declared outputs, events and methods, in their declared delivery.
//! - Input is never waited for, and never leads back into core.
//!
//! # What a server must keep
//!
//! None of these can be checked in a creator, so they are the server's:
//!
//! 1. **No run is orphaned.** A successor that gives the proof is offered
//!    every run of all the registrations it follows from, however many of
//!    them took nothing back. It gets them too, also from a registration
//!    outside its line that took one while it was away: that one is told
//!    `held_elsewhere`. It takes over at once from a connection the
//!    server still believes in, which gets `creator_replaced`. What that one
//!    said before is taken first.
//! 2. **No proof is guessed or lost.** A proof is random, and only its hash is
//!    stored. The newest of every line is kept for good, and all of them while
//!    a run or a stop depends on one. An unknown one is refused with
//!    [`RefusedCode::Proof`]. No start is sent before `list_done`, so that a
//!    creator has saved its proof before anything depends on it.
//! 3. **Every resume is answered**, and every announcement. Whoever was told
//!    that another holds a run is told when that one is gone.
//! 4. **No run goes on without a block.** When a block leaves with a run that
//!    is not over, bound ones included, its creator gets `block_closed`. The
//!    stop is stored and said again after each registration until it is
//!    answered.
//! 5. **`list_done` loses only runs of the caller's own line.** One that is
//!    still starting is asked for again instead, unless the server runs it
//!    itself. If `list_done` never comes, runs stay as they are.
//! 6. **An answer counts only from the connection that was asked**, and what
//!    is said about a run only from the registration that holds it. Both are
//!    checked before anything changes: request numbers are easy to guess.
//! 7. **Nothing is dropped in silence.** What is not taken gets `refused`, with
//!    what it named; the connection stays. The one exception is what crossed a
//!    `block_closed` on its way.
//! 8. **Nothing is repeated late.** A call, an answer or input with an
//!    operation is sent again at most [`REMEMBER_MS`] after it was first
//!    sent. After that its fate stays unknown.
//! 9. **Everything sent is paid for and bounded** ([`Limits`]). Credit is given
//!    back once a message is taken in and stored, never when someone read it.
//!    A message that is not paid for ends the connection unread. A linked
//!    creator has no credit; one that fills its queue is marked down.
//! 10. **A creator's word is only that.** Whom it names is recorded as
//!     vouched, and never as evidence of a person. A process a program of
//!     its own names is not used before the server has seen it itself.
//! 11. **What is no longer shared leaves no name**, in answers kept for
//!     retries either. It can be withdrawn by the creator's own id, in any
//!     state, also when it was away. **That id itself stays**, so that the
//!     same thing is never taken for a new one. A creator must never put a
//!     title, a path, a person's name or anything else private in it.
//! 12. **An id is forgotten only when nobody can miss it:** 90 days after its
//!     block left, if it ended or was archived. An id someone closed here, or
//!     whose thing is no longer shared, is kept for good. So is one while a
//!     stop is owed for its block, or an answer kept for a retry names it.
//! 13. **A run's [`Access`] is its own.** It is made new for each try at
//!     starting, never stored with options, and never printed.
//! 14. **A name or a reach a person chose stays** when a creator announces the
//!     same thing again. A chosen reach outlives the block too: closing it and
//!     opening it again shows it to nobody new. Facts that no longer fit how a
//!     block is wait until they do.
//! 15. **A stop is not forgotten because its creator was away.** Whoever takes
//!     back a run that was asked to stop is told so again, forced if it was,
//!     also when the run was lost in between.
//!
//! `phux-creator-kit` holds its own host to these in `tests/creators/`, and
//! runs its checks against any core that implements its `Core` trait.
//!
//! `phux-creator-kit` checks the rest against any creator. Nothing uses the
//! contract yet: it stands beside [`crate::ResourceHandle`] until each kind
//! moves over.

mod access;
mod ask;
mod call;
mod declare;
mod declare_check;
mod input;
mod linked;
mod message;
mod output;
mod port;
mod tag;
mod text;
mod values;

pub use access::{Access, Secret};
pub use ask::{
    Answer, AnswerBy, AnswerVerdict, Ask, AskForm, AskItem, AskOption, MAX_ASK_BYTES, Reply,
    WebLink,
};
pub use call::{
    Call, CallFailed, MAX_TELL_BYTES, REMEMBER_MS, StartFailed, TELL, TELL_FORMAT, TOLD_FORMAT,
    Tell, TellResult, WhenBusy, tell_spec,
};
pub use declare::{
    CONTRACT, Contributed, Contribution, Declaration, Delivery, Effect, EventSpec, Flavor,
    MethodSpec, Need, OutputSpec, Repeat,
};
pub use declare_check::{Fault, ReadDeclaration};
pub use input::{
    Credit, Credits, Encoded, FastInput, FastPort, Inline, Input, InputAct, InputClass,
    InputEncoder, InputError, InputVerdict, LaneGuard, Line as TypedLine, NotQueued, Prepared,
    Receipt,
};
pub use linked::{BlockIo, Carried, Creator, Local, Resume, Review, Start, Started};
pub use message::{
    Answered, Asked, Bytes as OpaqueText, FromCreator, Limits, Line, LineError, MAX_LINE_BYTES,
    OnRecord, Ready, RefusedCode, Reported, ToCore, ToCreator,
};
pub use output::{
    Adapt, Cut, CutWhy, Item, LogCursor, LogRecord, LogStep, MAX_BLOCKS, MAX_EVENT_BYTES,
    MAX_OPEN_ASKS, MAX_OPEN_ASKS_BYTES, MAX_RECORD_BYTES, MAX_RECORD_GAP, MAX_SNAPSHOT_BYTES,
    NewRecord, NewSnapshot, OpenView, SnapshotValue, ViewFailed, ViewLane, ViewStart,
};
pub use phux_core::block::{Claim, Role, Withdrawn};
pub use port::{
    Announce, Announced, BlockPort, Clear, CoreSide, CreatorPort, Gone, GoneWhy, LogWriter, Report,
    RunAnswer, RunAt, SnapshotWriter, StreamSide, StreamWriter, Undeclared,
};
pub use tag::{AskId, Body, Tag};
pub use values::{
    Activity, MAX_DIRECTORY_BYTES, MAX_LABEL_BYTES, MAX_STATUS_TEXT_BYTES, Progress, Refused, Size,
    SizeUnit, StartHints, StartSummary, Status, Stop, vouched,
};
