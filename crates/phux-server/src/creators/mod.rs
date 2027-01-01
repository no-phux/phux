//! The server's registry of creators: who is connected, as which
//! registration, and what each may say.
//!
//! It is the server's side of [`phux_resource::creator`], and keeps the rules
//! listed there under "What a server must keep". It owns the [`Model`] while
//! it runs, because every one of those rules is about what is on record.
//!
//! - [`Registry`] decides. It is one synchronous state machine: it takes a
//!   message or a request, commits what that changes, and only then says or
//!   does anything about it. It never waits and never calls into a creator.
//! - [`Line`] is a program of its own on the other end of a connection.
//! - [`Linked`] is a creator built into the server.
//! - [`Keep`] is where it stores things, and [`Around`] is the rest of the
//!   server.
//!
//! # Exactly once and in order
//!
//! What a creator says waits in one queue per connection. The first message
//! leaves the queue when what it changes is stored. While storing fails
//! nothing behind it goes ahead, its credit is not given back, and
//! [`Registry::retry`] tries again. A message that says nothing new is
//! answered here and changes no record.
//!
//! # How often one may write
//!
//! Credit bounds how much a creator says, and is given back as fast as it is
//! stored. So each creator also has a pace ([`WRITES_PER_SECOND`]), for all
//! its connections together. What
//! goes over it waits in the queue like what could not be stored, and
//! [`Registry::wakes_at`] says when to go on. The server reads nothing more
//! from a connection while [`Registry::takes_more`] says no.
//!
//! # Names
//!
//! A connection comes with the name its creator was installed under
//! ([`Registry::connect`]). This module believes that name. Checking it is
//! the work of the server's credentials, before it calls here.
//!
//! [`Model`]: phux_core::block::Model

mod about;
mod announce;
pub(crate) mod ask;
mod behind;
mod catalog;
mod commit;
mod conn;
mod edge;
mod leave;
mod live;
mod log;
mod pace;
mod port;
mod register;
mod registry;
mod request;
mod runs;
mod said;
mod sending;
mod snapshot;
mod take;
mod ties;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;

use phux_core::block::{
    BlockKey, CreatorGeneration, CreatorName, Effect, Op, Opaque, Payload, RunId, Transition,
};
use phux_core::{OperationId, ProcIdentity, Stamp};
use phux_resource::creator::{
    Access, Flavor, Item, Need, Refused, RunAt, Size, StartHints, Tag, ToCreator,
};

pub use ask::Method;
pub use catalog::Known;
pub use conn::{BAD_LINES, Line, Outgoing, QUEUED_BYTES, QUEUED_MESSAGES};
pub use edge::{Apply, MayGo, MayOpen, Starts};
pub use live::{MAX_IDS, MAX_SAVED_TOTAL, SETTLED_ASKS};
pub use log::{Added, LogKept, LogRead, Logs, LogsKept, MAX_BLOCK_LOG_BYTES, RunKept, RunsDropped};
pub use pace::{BURST, WRITES_PER_SECOND};
pub use port::{HandedOver, Linked};
pub use registry::{ConnId, Failed, Registry};
pub(crate) use request::new_blocks;
pub use request::{Asked, May};
pub use said::{STREAM_BYTES, STREAM_CHUNKS, Said};
pub use snapshot::{Seen, Snapshot};

/// SHA-256 of a creator's proof. Registrations that share one follow from one
/// another: they are one line.
pub type ProofHash = [u8; 32];

/// The lines that have a claim on a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lines {
    /// The one it began in, which gets it back from any other. When nobody
    /// can prove that line any more, the next that takes the run stands in its
    /// place.
    pub began: ProofHash,
    /// The one that had it last.
    pub last: ProofHash,
}

impl Lines {
    pub(super) fn has(&self, line: &ProofHash) -> bool {
        self.began == *line || self.last == *line
    }
}

/// The lines of each run on record.
pub type Homes = BTreeMap<(BlockKey, RunId), Lines>;

/// Where the registry stores things. Whatever returns `Ok` is on disk.
pub trait Keep {
    /// Why storing failed. The same call may work later.
    type Error: Display;

    /// Give a creator its next generation, and note the hash of its proof.
    /// Registrations with one hash are one line. The proofs of the lines in
    /// `held` stay on record.
    ///
    /// # Errors
    ///
    /// Nothing was stored.
    fn register(
        &mut self,
        creator: &CreatorName,
        declaration: &str,
        proof_hash: ProofHash,
        held: &BTreeSet<ProofHash>,
        now: Stamp,
    ) -> Result<CreatorGeneration, Self::Error>;

    /// Whether a creator was given the proof with this hash.
    ///
    /// # Errors
    ///
    /// It can't be read.
    fn knows_proof(
        &self,
        creator: &CreatorName,
        proof_hash: &ProofHash,
    ) -> Result<bool, Self::Error>;

    /// The lines of every run on record.
    ///
    /// # Errors
    ///
    /// It can't be read.
    fn homes(&self) -> Result<Homes, Self::Error>;

    /// Forget every proof a creator was given.
    ///
    /// # Errors
    ///
    /// All of them still count.
    fn cancel_proofs(&mut self, creator: &CreatorName) -> Result<(), Self::Error>;

    /// Write everything one request changed, in one piece.
    ///
    /// # Errors
    ///
    /// Nothing was stored.
    fn commit(
        &mut self,
        transition: &Transition,
        beside: &Beside,
        now: Stamp,
    ) -> Result<(), Self::Error>;

    /// How a block starts and what it saved.
    ///
    /// # Errors
    ///
    /// It can't be read.
    fn payload(&self, block: BlockKey) -> Result<Option<Payload>, Self::Error>;

    /// How many bytes each block has saved.
    ///
    /// # Errors
    ///
    /// It can't be read.
    fn saved_bytes(&self) -> Result<BTreeMap<BlockKey, u64>, Self::Error>;

    /// Every creator that was ever here, and the text of what it last
    /// declared. Absent: it never registered.
    ///
    /// # Errors
    ///
    /// It can't be read.
    fn known_creators(&self) -> Result<Vec<(CreatorName, Option<String>)>, Self::Error>;
}

/// What travels beside a request to the store.
#[derive(Debug, Clone, Default)]
pub struct Beside {
    /// How to start each new block.
    pub options: BTreeMap<BlockKey, Opaque>,
    /// What each block saved.
    pub saved: BTreeMap<BlockKey, Opaque>,
    /// Blocks that are no longer shared, and the name each had. It goes from
    /// everything stored.
    pub forget: BTreeMap<BlockKey, Option<String>>,
    /// The lines of each run that begins or changes hands. Kept as long as the
    /// run is on record.
    pub homes: Vec<((BlockKey, RunId), Lines)>,
}

/// The rest of the server, as the registry needs it.
pub trait Around {
    /// Add to one of a run's outputs. The registry has checked who speaks.
    ///
    /// # Errors
    ///
    /// [`Refused`] for what the output is not declared to take.
    fn output(
        &mut self,
        at: RunAt,
        flavor: &Flavor,
        output: &Tag,
        item: Item,
        by: &CreatorName,
        now: Stamp,
    ) -> Result<(), Refused>;

    /// The highest number of the creator's own in each log of a run.
    fn logs(&self, block: BlockKey, run: RunId) -> BTreeMap<Tag, u64>;

    /// A way into phux for one try at starting a run. A new one each time,
    /// and never the same twice.
    fn access(&mut self, block: BlockKey, run: RunId) -> Option<Access>;

    /// What this block is started with: `stored`, without what an earlier run
    /// left when each begins as the block was made. `has_run`: this server had
    /// it run before.
    fn starts_with(&self, block: BlockKey, has_run: bool, stored: Payload) -> Payload;

    /// Whether each run of this block begins as the block was made, whatever
    /// the run before it left.
    fn begins_as_made(&self, block: BlockKey) -> bool;

    /// Whether this server has seen that very process itself.
    fn has_seen(&self, proc: &ProcIdentity) -> bool;

    /// Something happened. It is stored already.
    fn news(&mut self, news: News);
}

/// One commit, with what the rest of the server needs to tell of it.
#[derive(Debug, Clone)]
pub struct Committed {
    /// What was asked. Of several reports in one commit it is the first, and
    /// those only ever lose a run, start it again or correct its facts. It can
    /// hold a name that is taken back later: whoever keeps it lets go of it at
    /// [`News::Forget`].
    pub op: Op,
    /// The name a client gave it. Absent for what a creator or the server
    /// says.
    pub operation: Option<OperationId>,
    /// What was written.
    pub transition: Transition,
    /// When.
    pub at: Stamp,
}

/// What the rest of the server learns.
#[derive(Debug, Clone)]
pub enum News {
    /// Records changed: for the journal and everyone who watches. How a run
    /// ended is in its [`RunChanged`](phux_core::block::Event::RunChanged),
    /// also when its block went with it.
    Committed(Box<Committed>),
    /// A block is no longer shared, and its name must be found nowhere: clear
    /// everything only the server keeps about it, which is its outputs, its
    /// logs and what the journal says of it, and tell every client and hub to
    /// clear theirs.
    Forget(BlockKey),
    /// Something for another host, or a process no creator holds.
    Effect(Effect),
    /// What a block is doing or asking has changed.
    Live(BlockKey),
    /// A creator has a run by its own word, which may be one that it had. It
    /// heard nothing while it was away.
    Resumed(RunAt),
    /// An event, for whoever subscribed.
    Event {
        /// The run.
        at: RunAt,
        /// Its name.
        name: Tag,
        /// What hearing it takes. By the time it is told, its block may be
        /// gone from the registry.
        need: Need,
        /// Its body.
        body: Opaque,
    },
    /// A creator said that it announced all it has.
    Up(CreatorName),
    /// A creator is gone, and why.
    Down {
        /// The creator.
        creator: CreatorName,
        /// Its registration, if it had one.
        generation: Option<CreatorGeneration>,
        /// Why, for a person.
        why: String,
    },
}

/// The other end of a connection. Saying something never waits and never
/// leads back into the registry.
pub trait Peer: std::fmt::Debug {
    /// Queue a message.
    ///
    /// # Errors
    ///
    /// [`NotReading`] when it is gone or its queue is full. It is then given
    /// up.
    fn say(&self, message: ToCreator) -> Result<(), NotReading>;

    /// A block is gone, and no run of it is left to end. A creator built into
    /// the server lets go of what it kept of it; any other keeps nothing here.
    fn let_go(&self, _: BlockKey) {}

    /// How many more messages it takes of what can wait, such as everything
    /// that piled up while it was away. Room is left for what can't.
    fn room(&self) -> usize {
        usize::MAX
    }
}

/// A creator does not take what it is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotReading;

/// How a new block is shown, for the program that starts in it. None of it is
/// stored, so a start that has to be repeated goes without.
#[derive(Debug, Clone, Default)]
pub struct Opening {
    /// Its size.
    pub size: Option<Size>,
    /// Where it was opened.
    pub hints: StartHints,
}
