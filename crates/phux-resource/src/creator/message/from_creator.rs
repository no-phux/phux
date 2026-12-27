//! What a creator that is a program of its own says to core.

use phux_core::block::{BlockKey, BlockRef, CreatorGeneration, ExternalId, Withdrawn};
use phux_core::{OperationId, ProcIdentity};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Answered, Bytes};
use crate::creator::access::Secret;
use crate::creator::ask::AnswerVerdict;
use crate::creator::call::{CallFailed, StartFailed};
use crate::creator::linked::Review;
use crate::creator::output::{Cut, ViewFailed};
use crate::creator::port::{Announce, RunAt};
use crate::creator::tag::AskId;
use crate::creator::values::Refused;

/// What a creator says to core, apart from what it says about a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromCreator {
    /// The first message on a connection.
    CreatorRegister {
        /// What it declares, read by [`crate::creator::Declaration::read`].
        declaration: Value,
        /// The proof any earlier registration of its own was given. It then
        /// follows from that one: it takes over at once, also from a
        /// connection core still believes in, and is offered every run of all
        /// the registrations before it. Without one it starts anew beside
        /// whoever is there. A proof core does not know is refused
        /// ([`RefusedCode::Proof`](super::RefusedCode)); a number would only
        /// be a guess.
        #[serde(default)]
        proof: Option<Secret>,
    },
    /// It still holds a run, which this registration owns from now on if
    /// `run_answered` says so. Needed for runs core asked for; something that
    /// was announced is taken back by announcing it again. A run that was still starting is running. Said
    /// again for a run it already owns, it only adds the process.
    RunResumed {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// Its process. Only the creator's word: core uses it for nothing
        /// before it has seen that process itself.
        #[serde(default)]
        proc: Option<ProcIdentity>,
    },
    /// Everything that still exists has been announced or resumed. A run of
    /// its own line that was not is lost. One it was only offered, because
    /// nobody holds it, is left as it was: whoever has it may be back in a
    /// moment.
    ListDone {
        /// The registration.
        generation: CreatorGeneration,
    },
    /// A run started. Harmless for a run it already took back.
    BlockStarted {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// Its process. Only the creator's word: core uses it for nothing
        /// before it has seen that process itself.
        #[serde(default)]
        proc: Option<ProcIdentity>,
    },
    /// A run did not start.
    BlockFailed {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// Why.
        failed: StartFailed,
    },
    /// What saved options would run.
    StartReview {
        /// The request.
        request: u32,
        /// The answer.
        answer: Answered<Review, Refused>,
    },
    /// Something that already exists.
    BlockAnnounce {
        /// The registration.
        generation: CreatorGeneration,
        /// It.
        announce: Box<Announce>,
    },
    /// It takes an announced block back.
    BlockWithdraw {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// Why.
        why: Withdrawn,
    },
    /// It takes back whatever its own id names, without holding the run: it
    /// was closed to phux while the connection was down. Said before
    /// `list_done`. Core forgets everything about it but that id. A block left out of the list is only lost, and keeps its
    /// name.
    BlockWithdrawExternal {
        /// The registration.
        generation: CreatorGeneration,
        /// Its own id.
        external: ExternalId,
        /// Why.
        why: Withdrawn,
    },
    /// It ties a block to others anew, within what
    /// [`CreatorPort::rebind`](crate::creator::CreatorPort::rebind) allows.
    BlockRebind {
        /// The run.
        #[serde(flatten)]
        at: RunAt,
        /// The block it now lives and dies with.
        #[serde(default)]
        bound_to: Option<BlockKey>,
        /// The block it can now be seen running in.
        #[serde(default)]
        runs_in: Option<BlockRef>,
    },
    /// A method's result.
    BlockResult {
        /// The request.
        request: u32,
        /// The result.
        answer: Answered<Bytes, CallFailed>,
    },
    /// The picture a viewer starts from.
    BlockCut {
        /// The request.
        request: u32,
        /// The picture.
        answer: Answered<Cut, ViewFailed>,
    },
    /// What a later run would need.
    BlockSaved {
        /// The request.
        request: u32,
        /// It, or nothing.
        answer: Answered<Option<Bytes>, Refused>,
    },
    /// What became of an answer.
    AnswerTaken {
        /// The run that asked.
        #[serde(flatten)]
        at: RunAt,
        /// The question.
        ask: AskId,
        /// The answer.
        operation: OperationId,
        /// What became of it.
        verdict: AnswerVerdict,
    },
    /// It does not know that message.
    Unsupported {
        /// Its type.
        what: String,
        /// The request in it, if there was one.
        #[serde(default)]
        request: Option<u32>,
    },
}
