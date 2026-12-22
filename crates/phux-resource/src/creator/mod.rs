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
//! # What core relies on
//!
//! - One start per run, one end per run, and nothing after the end.
//! - The same [`ExternalId`](phux_core::block::ExternalId) always means the
//!   same thing on the creator's side.
//! - Only declared outputs, events and methods, in their declared delivery.
//! - Input is never waited for, and never leads back into core.
//!
//! `phux-creator-kit` checks these against any creator. Nothing uses the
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
    Call, CallFailed, MAX_TELL_BYTES, StartFailed, TELL, TELL_FORMAT, TOLD_FORMAT, Tell,
    TellResult, WhenBusy, tell_spec,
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
    MAX_OPEN_ASKS, MAX_RECORD_BYTES, MAX_SNAPSHOT_BYTES, NewRecord, NewSnapshot, OpenView,
    SnapshotValue, ViewFailed, ViewLane, ViewStart,
};
pub use phux_core::block::{Claim, Role, Withdrawn};
pub use port::{
    Announce, Announced, BlockPort, CoreSide, CreatorPort, Gone, GoneWhy, LogWriter, Report,
    RunAnswer, RunAt, SnapshotWriter, StreamSide, StreamWriter, Undeclared,
};
pub use tag::{AskId, Body, Tag};
pub use values::{
    Activity, MAX_DIRECTORY_BYTES, MAX_LABEL_BYTES, MAX_STATUS_TEXT_BYTES, Progress, Refused, Size,
    SizeUnit, StartHints, StartSummary, Status, Stop, vouched,
};
