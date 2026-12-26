//! What core says to a creator that is a program of its own.

use phux_core::InstanceId;
use phux_core::block::{
    BlockKey, BlockRef, CreatorGeneration, ExternalId, FlavorName, HostKey, Opaque, RunId, RunState,
};
use serde::{Deserialize, Serialize};

use super::Answered;
#[expect(unused_imports, reason = "for the documentation")]
use super::FromCreator;
use crate::creator::access::Secret;
use crate::creator::ask::Answer;
use crate::creator::call::Call;
use crate::creator::declare::Contributed;
use crate::creator::input::Input;
use crate::creator::linked::Start;
use crate::creator::output::OpenView;
use crate::creator::port::{Announced, Gone, RunAnswer, RunAt};
use crate::creator::tag::Tag;
use crate::creator::values::{Refused, Size, Stop};

/// What core says to a creator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToCreator {
    /// It is registered.
    CreatorReady(Ready),
    /// It is not, or it broke a limit, and the connection ends. Runs it held
    /// stay as they are, as after any other cut.
    CreatorRefused {
        /// What to do about it.
        code: RefusedCode,
        /// Everything that was wrong, for a person.
        why: Vec<String>,
    },
    /// Someone else registered with its proof
    /// ([`FromCreator::CreatorRegister`]), and the connection ends.
    ///
    /// Whoever reads this lets go of its runs, does not connect again by
    /// itself, and tells a person. It is the older of two copies: usually the
    /// one that is being replaced, but if both came back by themselves they
    /// would throw each other out forever.
    CreatorReplaced,
    /// Start a run. Answered with `block_started` or `block_failed`.
    ///
    /// Core says it again, after `list_done`, to a proven successor that did
    /// not resume a run still starting: the first one may never have arrived.
    /// So a creator notes the block and run before it starts anything, and
    /// never starts the same two twice. Repeated by a server that restarted
    /// it has no size and no hints, which are not stored, and another way in
    /// ([`Start::access`]): for a run the creator already has, that one
    /// replaces the first.
    BlockStart {
        /// The registration that will own it.
        generation: CreatorGeneration,
        /// The run.
        start: Box<Start>,
    },
    /// Say what saved options would run. Answered with `start_review`.
    ReviewStart {
        /// Names the answer.
        request: u32,
        /// The flavor.
        flavor: FlavorName,
        /// The options.
        #[serde(with = "crate::creator::text::opaque")]
        saved: Opaque,
        /// What an earlier run of the block left with `block_keep`. It may say
        /// how to go on.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "crate::creator::text::opaque_or_none"
        )]
        kept: Option<Opaque>,
    },
    /// An answer to `run_resumed`. Every one gets this.
    RunAnswered {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// What became of it.
        answer: RunAnswer,
    },
    /// Whoever held a run this registration was refused is gone. It may
    /// resume it, or announce it again.
    BlockReleased {
        /// The block.
        block: BlockKey,
        /// Its run.
        run: RunId,
        /// The creator's own id for it, if it was announced.
        #[serde(default)]
        external: Option<ExternalId>,
    },
    /// An answer to `block_announce`.
    BlockAnnounced {
        /// What was announced.
        external: ExternalId,
        /// What became of it.
        answer: Answered<Announced, Refused>,
    },
    /// Input.
    BlockInput {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// The input. One with an operation is answered with `input_taken`.
        input: Input,
    },
    /// A new size, and once after each `run_resumed` and each announcement that
    /// takes a run back, for who has been away.
    BlockResize {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// The size.
        size: Size,
    },
    /// Whether anyone looks at an output, on every change and once after each
    /// start, `run_resumed` and announcement that takes a run back.
    ///
    /// Nobody looking stops no run and no work: only drawing for nobody does.
    /// Once somebody looks again, show what is true then. A method that reads
    /// is answered from that too, for whoever uses it needs no view.
    BlockWatched {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// The output.
        output: Tag,
        /// Whether.
        watched: bool,
    },
    /// Use a method that changes nothing. Answered with `block_result`.
    BlockRead(Asked),
    /// Use a method that changes something. Answered with `block_result`.
    BlockCall(Asked),
    /// A viewer wants a stream. Answered with `block_cut`.
    BlockView {
        /// Names the answer.
        request: u32,
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// What it wants.
        view: OpenView,
    },
    /// Room for this many more bytes ([`Limits::credit`]).
    Credit {
        /// How many.
        bytes: u64,
    },
    /// An answer to a question. Answered with `answer_taken`.
    BlockAnswer {
        /// The run that asked.
        #[serde(flatten)]
        at: RunAt,
        /// The answer.
        answer: Box<Answer>,
    },
    /// Say what a later run would need. Answered with `block_saved`.
    BlockSave {
        /// Names the answer.
        request: u32,
        /// The run.
        #[serde(flatten)]
        at: RunAt,
    },
    /// Stop. Answered with `block_ended` when it has.
    ///
    /// Also sent when the server stops for good, for every run that does not
    /// live elsewhere ([`EndsWith`](phux_core::block::EndsWith)). One that is
    /// replaced, or killed, says nothing and the connection drops. Another may
    /// follow it at once, so such a run is kept for 30 seconds and ends after
    /// them.
    BlockStop {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// How.
        how: Stop,
    },
    /// The block is gone, and its run is not over ([`Gone`]).
    ///
    /// Answered with `block_ended`; for something the creator announced and
    /// lets go on, with `block_withdraw`, `archived` if it may still be named
    /// here and `not_shared` if it must be forgotten; and for a run it knows nothing of,
    /// with `block_lost`: core then looks for the process itself, if it knows
    /// one. Core says it again after every registration until one of them
    /// comes, so closing something while its creator is away still ends it.
    BlockClosed {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// How it left, and how to end the run.
        gone: Gone,
    },
    /// Something it said was not taken: it named an old run, an undeclared
    /// output, or a block that is not its own.
    Refused {
        /// The type of the message.
        what: String,
        /// Why.
        why: String,
        /// The block it named.
        #[serde(default)]
        block: Option<BlockKey>,
        /// The run it named.
        #[serde(default)]
        run: Option<RunId>,
        /// The creator's own id it named.
        #[serde(default)]
        external: Option<ExternalId>,
        /// The request it answered.
        #[serde(default)]
        request: Option<u32>,
    },
    /// This phux does not know that message.
    Unsupported {
        /// Its type.
        what: String,
    },
}

/// Why a creator was refused, as far as it can act on it. An unknown word is
/// [`Self::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusedCode {
    /// Its declaration can't be used. It must be changed.
    Declaration,
    /// It is not who this connection was made for.
    Name,
    /// Core does not know the proof it gave. Core keeps the newest proof of
    /// every line for good, and all of them while a run or a stop depends on
    /// one, so nothing the creator had is still on record. It ends what it
    /// still has and registers again without a proof.
    Proof,
    /// It sent more than it had credit for.
    Credit,
    /// Another reason.
    #[serde(other)]
    Other,
}

/// What a creator learns when it is registered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    /// This registration. Already stored, and higher than every earlier one.
    pub generation: CreatorGeneration,
    /// What its successor says to be recognized
    /// ([`FromCreator::CreatorRegister`]). The same for every registration
    /// that follows from the first.
    ///
    /// **It is a password.** Whoever has it, on a connection made for this
    /// creator, gets everything the creator has. It is saved before
    /// `list_done` is said, in a file only its owner can read, and is never
    /// logged and never copied to a second installation.
    pub proof: Secret,
    /// The host.
    pub host: HostKey,
    /// The server process.
    pub server: InstanceId,
    /// How much it may send.
    pub limits: Limits,
    /// Every run it may take back: those of all the registrations it follows
    /// from, or, for one that follows from none, those nobody holds.
    ///
    /// It resumes those it still has, and those it knows are over: for one
    /// that ended it says so again right after, because core may have
    /// stopped before it wrote the end down. Then it says `list_done`.
    pub runs: Vec<OnRecord>,
}

/// How much a creator may send. More than one of these at once is not taken,
/// and more than [`Self::credit`] ends the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Bytes in one line.
    pub line: u64,
    /// Bytes in one record.
    pub record: u64,
    /// Bytes in one snapshot.
    pub snapshot: u64,
    /// Bytes in the body of one event.
    pub event: u64,
    /// Questions one run may have open. All of them together may also be no
    /// longer than [`crate::creator::MAX_OPEN_ASKS_BYTES`].
    pub asks: u64,
    /// Blocks it may have.
    pub blocks: u64,
    /// Bytes before it must wait for `credit`.
    ///
    /// Every message after `creator_register` costs its whole length as it is
    /// sent, before any compression, whatever it says: nothing it can send is
    /// free. For a line that is its bytes in UTF-8 without the line ending. An answer costs too, so core gives credit back once it has taken
    /// a message in, and never waits for someone to read what it said. It is
    /// never less than the longest message, which could not be sent
    /// otherwise.
    pub credit: u64,
}

/// A run core has a creator down for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnRecord {
    /// The block.
    pub block: BlockRef,
    /// The run.
    pub run: RunId,
    /// What it is: a flavor it declared, or did when the run began.
    pub flavor: FlavorName,
    /// The plugin's flavor it was asked for by.
    #[serde(default)]
    pub contributed: Option<Contributed>,
    /// The creator's own id for it, if it was announced.
    #[serde(default)]
    pub external: Option<ExternalId>,
    /// What core last knew.
    pub state: RunState,
}

/// A method in use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// Names the answer.
    pub request: u32,
    /// The run it is asked of, or nothing for the creator itself.
    #[serde(default)]
    pub of: Option<RunAt>,
    /// The use.
    pub call: Call,
}
