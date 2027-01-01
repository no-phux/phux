//! What a block shows, in each of the three ways it can reach a viewer.

use std::fmt;
use std::sync::Arc;

use phux_core::block::{Attribution, Claim, RunId};
use phux_core::{InstanceId, Stamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::mpsc;

use super::tag::{Body, Tag};
use super::values::Size;

/// Most bytes in one record of a log.
pub const MAX_RECORD_BYTES: usize = 64 * 1024;

/// Most records that may be missing before one ([`NewRecord::source_seq`]).
/// More is not a gap but a mistake, such as a time used as a number, and
/// everything after it would count as a repeat.
pub const MAX_RECORD_GAP: u64 = 1_000_000_000;

/// Most bytes in the body of an event.
pub const MAX_EVENT_BYTES: usize = 64 * 1024;

/// Most questions one run may have open.
pub const MAX_OPEN_ASKS: usize = 32;

/// Most bytes all of them may have together, each written as text. A question
/// alone may have [`super::MAX_ASK_BYTES`].
pub const MAX_OPEN_ASKS_BYTES: usize = 1024 * 1024;

/// Most blocks one creator may have.
pub const MAX_BLOCKS: usize = 4096;

/// Most bytes in a snapshot.
pub const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;

/// A record a creator adds to a log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRecord {
    /// What kind of record, in the creator's words.
    pub kind: Tag,
    /// When it was written, for one older than this message. Core keeps it
    /// unless it is later than core's own clock.
    #[serde(default)]
    pub at: Option<Stamp>,
    /// The creator's own number for it: 1 for a run's first record, and then
    /// one more each time. 0 is refused.
    /// Core ignores a repeat, so a creator that is not sure a record arrived
    /// sends it again. A number that is skipped is a record that was lost,
    /// and core shows a gap there, of at most [`MAX_RECORD_GAP`].
    #[serde(default)]
    pub source_seq: Option<u64>,
    /// Who wrote it, when a block takes messages from several people.
    #[serde(default)]
    pub by: Option<Claim>,
    /// The creator kept something back, such as a private message.
    #[serde(default)]
    pub withheld: bool,
    /// The record.
    #[serde(default)]
    pub body: Body,
}

/// A record as core keeps it and a viewer sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    /// Its number in the run, without gaps.
    pub seq: u64,
    /// When it was written, as far as anyone said, else when core got it.
    pub at: Stamp,
    /// What kind of record.
    pub kind: Tag,
    /// Who wrote it.
    pub by: Option<Attribution>,
    /// Whether something was kept back.
    pub withheld: bool,
    /// The record.
    pub body: Body,
    /// The creator's own number.
    pub source_seq: Option<u64>,
}

/// How far a viewer has read.
///
/// The run is part of it, because the next run counts from the start again.
/// So is the server process that began the log: a log is kept in memory, and
/// after a cold start the same run begins another one. A position in one log
/// is never read against another; the viewer starts over instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LogCursor {
    /// The run.
    pub run: RunId,
    /// The server process that began the log. One that took it over in an
    /// upgrade keeps the name.
    pub began: InstanceId,
    /// The last record read, or zero.
    pub after: u64,
}

/// The next thing a log's viewer learns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogStep {
    /// A record.
    Record(Box<LogRecord>),
    /// These are gone, both ends included.
    Gap {
        /// The first one missing.
        from: u64,
        /// The last one missing.
        to: u64,
    },
    /// The run ended and there is no more.
    End,
}

/// A snapshot as its creator gives it. It replaces the last one whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewSnapshot {
    /// Which of the output's formats it is in.
    pub format: Tag,
    /// The size it was made for.
    #[serde(default)]
    pub size: Option<Size>,
    /// The value.
    #[serde(default)]
    pub body: Body,
}

/// A snapshot as core keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotValue {
    /// Rises with every value, so a viewer can tell it has the newest.
    pub version: u64,
    /// The value.
    pub value: NewSnapshot,
}

/// A whole picture of a stream at one point in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    /// Which of the output's formats it is in.
    pub format: Tag,
    /// The size a viewer must take on before it draws this.
    #[serde(default)]
    pub size: Option<Size>,
    /// Every chunk up to this number is in it.
    pub after: u64,
    /// It leaves out older output that the creator still has, and that a
    /// viewer may ask for in the terms of the format.
    #[serde(default)]
    pub leaves_out: bool,
    /// The picture.
    #[serde(default)]
    pub body: Body,
}

/// Why a stream starts over for everyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutWhy {
    /// Its size changed.
    Resized,
    /// The run is over and this is the last picture. Who has everything that
    /// is in it already may not get it.
    Final,
    /// The creator lost its place.
    Restarted,
}

/// One thing a creator adds to an output. Which of them fits is set by the
/// output's declared delivery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    /// A stream's next change, in the format of its last picture.
    Chunk {
        /// One more than the last.
        seq: u64,
        /// The change.
        body: Body,
    },
    /// A stream's new picture, for everyone.
    Cut {
        /// Why.
        why: CutWhy,
        /// The picture.
        cut: Cut,
    },
    /// A log's next record.
    Record(NewRecord),
    /// A snapshot's new value.
    Snapshot(NewSnapshot),
}

/// One viewer asks for a stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenView {
    /// The output.
    pub output: Tag,
    /// The formats the viewer can draw, the best first.
    pub formats: Vec<Tag>,
    /// The viewer's size.
    #[serde(default)]
    pub size: Option<Size>,
    /// What the viewer last sent up (`VIEW_UP`), in the terms of its format,
    /// such as how much of what is older the picture is to have. It is good
    /// for one picture, and a creator may leave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<Body>,
}

/// How one viewer of a stream is served.
#[derive(Debug)]
pub enum ViewStart {
    /// Core sends this picture, then every chunk after it, the same ones
    /// every other viewer gets.
    Shared {
        /// The picture, already fit for this viewer.
        cut: Cut,
        /// How to fit each chunk to it, when it can't draw them as they are.
        /// Only a linked creator can say.
        adapt: Option<Adapt>,
    },
    /// The creator sends this viewer its own messages. Only a linked creator
    /// can.
    Own(ViewLane),
}

/// Fits a stream's chunks to one viewer, such as one with fewer colors.
///
/// Called for every chunk on whatever thread serves the viewer, so it may
/// not wait. It keeps nothing from one chunk to the next: core may skip some
/// and start over from a new picture.
#[derive(Clone)]
pub struct Adapt(Arc<dyn Fn(&Body) -> Body + Send + Sync>);

impl Adapt {
    /// Fit each chunk with `fit`.
    pub fn new(fit: impl Fn(&Body) -> Body + Send + Sync + 'static) -> Self {
        Self(Arc::new(fit))
    }

    /// `chunk`, as this viewer can draw it.
    #[must_use]
    pub fn fit(&self, chunk: &Body) -> Body {
        (self.0)(chunk)
    }
}

impl fmt::Debug for Adapt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Adapt")
    }
}

/// A private conversation between one viewer and a creator. Core carries it
/// and reads none of it. Dropping either end ends the view.
#[derive(Debug)]
pub struct ViewLane {
    /// To the viewer.
    pub to_viewer: mpsc::Receiver<Body>,
    /// From the viewer: what it has drawn, and what else it asks for.
    pub to_creator: mpsc::Sender<Body>,
}

/// Why a view did not start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "snake_case")]
pub enum ViewFailed {
    /// None of the viewer's formats is one it has.
    #[error("no format in common")]
    NoFormat,
    /// Another reason.
    #[error("{why}")]
    Refused {
        /// Why.
        why: String,
    },
}
