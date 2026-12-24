//! What a creator sends.

use super::{Announce, Claim, CutWhy, InputVerdict, StartSummary, Withdrawn};
use crate::v2::ask::{Ask, Verdict};
use crate::v2::declaration::Declaration;
use crate::v2::keys::{BlockKey, BlockRef, CreatorGeneration, OperationId, RunId, Stamp};
use crate::v2::message::messages;
use crate::v2::names::{AskId, ExternalId};
use crate::v2::open::{Kept, Open};
use crate::v2::run::{Outcome, ProcIdentity};
use crate::v2::server::Failure;
use crate::v2::status::{Size, Status};
use crate::v2::value::{Data, Opaque, Secret, Text, Written};

messages! {
    /// A message from a creator to the server.
    pub enum FromCreator {
        /// Says what it can make. A creator's first message.
        ///
        /// A refusal is an `ERROR` whose reason is `declaration` (it must be
        /// changed), `name` (it is not who this connection was made for),
        /// `proof` (nothing it had is on record: end what is left, and
        /// register without one) or another word.
        Register = 0x42 "CREATOR_REGISTER" => "CREATOR_READY" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// What it can make and do.
            declaration: Written<Declaration> = 7,
            /// The proof an earlier registration of its own was given. It
            /// then goes on from that one: it takes over at once, also from a
            /// connection the server still believes in, and is offered every
            /// run of all the registrations before it. Without one it starts
            /// anew beside whoever is there.
            proof: Option<Secret> = 8,
        }
        /// It still has a run.
        ///
        /// The run moves to its new generation if the answer says so. It may
        /// say this again for a run it already took back, to
        /// add the process. A `BLOCK_LOST` after it means that it could not
        /// take it back after all. For a run it knows is over it says this
        /// too, and then the end again: the server may have stopped before it
        /// wrote that down.
        RunResumed = 0x43 "RUN_RESUMED" => "RUN_ANSWERED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The run's process, when there is one.
            proc: Option<Box<Kept<ProcIdentity>>> = 7,
        }
        /// It has named everything it still has.
        ///
        /// A run of its own line that it
        /// left out is lost. One it was only offered, because nobody holds
        /// it, stays as it was.
        ListDone = 0x44 "LIST_DONE" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
        }
        /// A block it was asked to start runs.
        Started = 0x45 "BLOCK_STARTED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The run's process, when there is one.
            proc: Option<Box<Kept<ProcIdentity>>> = 7,
        }
        /// A block it was asked to start never did.
        StartFailed = 0x46 "BLOCK_FAILED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// How far it got, in the creator's words.
            stage: String = 7,
            /// The OS error, when there is one.
            errno: Option<i32> = 8,
            /// What to tell a person.
            message: String = 9,
        }
        /// Something that already exists is a block.
        AnnounceBlock = 0x47 "BLOCK_ANNOUNCE" => "BLOCK_ANNOUNCED" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// What it is.
            what: Box<Announce> = 7,
        }
        /// An announced block is no longer there.
        Withdraw = 0x48 "BLOCK_WITHDRAW" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// Why.
            why: Box<Open<Withdrawn>> = 7,
        }
        /// It takes back whatever its own id names, without holding the run:
        /// that went while the connection was down. Said before `LIST_DONE`.
        WithdrawExternal = 0x3E "BLOCK_WITHDRAW_EXTERNAL" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// Its own id for it.
            external: ExternalId = 7,
            /// Why.
            why: Box<Open<Withdrawn>> = 8,
        }
        /// It ties a block to others anew, as when a conversation goes on in
        /// another terminal. Both links are replaced; one left out is
        /// removed.
        Rebind = 0x39 "BLOCK_REBIND" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The block it now lives and dies with.
            bound_to: Option<BlockKey> = 7,
            /// The block it can now be seen running in.
            runs_in: Option<BlockRef> = 8,
        }
        /// What became of input that carried an operation id.
        InputTaken = 0x49 "INPUT_TAKEN" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The input.
            operation: OperationId = 7,
            /// What.
            verdict: InputVerdict = 8,
            /// Why, when it was refused.
            why: Option<String> = 9,
        }
        /// What a method returned.
        MethodResult = 0x4A "BLOCK_RESULT" {
            /// The server's request.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The result.
            result: Opaque = 7,
        }
        /// It did not do what the server asked.
        RequestFailed = 0x3A "REQUEST_FAILED" {
            /// The server's request.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// What that promises.
            failure: Failure = 7,
            /// What to tell a person.
            why: String = 8,
        }
        /// It does not know a message the server sent. The connection goes
        /// on.
        NotKnown = 0x3B "UNSUPPORTED" {
            /// The server's request, if it had one.
            request_id: Option<u32> = 1,
            /// The message's name, or its type byte in hex.
            what: String = 7,
        }
        /// A picture of a stream: for one new view, or a new one for all.
        Cut = 0x4B "BLOCK_CUT" {
            /// The `BLOCK_VIEW` it answers. Absent: every view starts over
            /// from it.
            request_id: Option<u32> = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The output's declared name.
            output: Text = 7,
            /// The format it is in.
            format: Text = 8,
            /// The output it includes: a view goes on after this.
            after: u64 = 9,
            /// The size a view must take on before it draws this.
            size: Option<Size> = 10,
            /// Why every view starts over.
            why: Option<CutWhy> = 11,
            /// The bytes, or some of them.
            bytes: Data = 12,
            /// Whether more of it follows.
            more: Option<bool> = 13,
            /// Whether it leaves out older output that the creator still has.
            leaves_out: Option<bool> = 14,
        }
        /// Output of a stream.
        StreamOutput = 0x4C "BLOCK_OUTPUT" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The output's declared name.
            output: Text = 7,
            /// Its number, one more than the last.
            seq: u64 = 8,
            /// The bytes.
            bytes: Data = 9,
        }
        /// One record of a log.
        LogOutput = 0x4D "BLOCK_LOG" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The output's declared name.
            output: Text = 7,
            /// The creator's own number for it, one more than the last within
            /// the run, from 1. One the server has already is ignored, and one that
            /// is skipped is shown as a gap.
            source_seq: Option<u64> = 8,
            /// When. Absent, or later than the server's own clock: now.
            at: Option<Stamp> = 9,
            /// What kind of record, in the creator's words.
            kind: Text = 10,
            /// Whether something was kept back.
            withheld: Option<bool> = 11,
            /// Who wrote it, when that is not the block itself. Leave it out
            /// of what an agent streams.
            by: Option<Box<Kept<Claim>>> = 12,
            /// The record.
            body: Data = 13,
        }
        /// The newest value of a snapshot.
        SnapshotOutput = 0x4E "BLOCK_SNAPSHOT" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The output's declared name.
            output: Text = 7,
            /// The format it is in.
            format: Text = 9,
            /// How large it is.
            size: Option<Size> = 10,
            /// The value: at most 4 MiB.
            body: Data = 11,
        }
        /// What a block says about itself.
        StatusChanged = 0x4F "BLOCK_STATUS" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// Its whole status.
            status: Box<Kept<Status>> = 7,
        }
        /// An event of the creator's own.
        Reported = 0x32 "BLOCK_EVENT" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The event's declared name.
            name: String = 7,
            /// Its body.
            body: Option<Opaque> = 8,
        }
        /// A block asks something, or changed a question.
        Asked = 0x33 "BLOCK_ASK" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The question.
            ask: Box<Ask> = 7,
        }
        /// A question no longer waits.
        Unasked = 0x34 "BLOCK_UNASK" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The question.
            ask: AskId = 7,
        }
        /// What became of an answer.
        AnswerTaken = 0x35 "ANSWER_TAKEN" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The question.
            ask: AskId = 7,
            /// The answer.
            operation: OperationId = 8,
            /// What.
            verdict: Verdict = 9,
            /// Why, when it was refused.
            why: Option<String> = 10,
        }
        /// What it needs to start a block again as it is now.
        Saved = 0x36 "BLOCK_SAVED" {
            /// The server's request.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// That: at most 1 MiB. Absent: nothing.
            state: Option<Opaque> = 7,
        }
        /// Keep this for a later run, though nobody asked: a run that is gone
        /// can't answer `BLOCK_SAVE`.
        Keep = 0x3D "BLOCK_KEEP" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// What to keep: at most 1 MiB. It takes the place of what was
            /// kept before.
            state: Opaque = 7,
        }
        /// A run ended.
        Ended = 0x37 "BLOCK_ENDED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// How.
            outcome: Box<Open<Outcome>> = 7,
        }
        /// It lost hold of a run, which may still be going.
        Lost = 0x3C "BLOCK_LOST" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
        }
        /// What starting saved options would really run.
        Reviewed = 0x38 "START_REVIEW" {
            /// The server's request.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The options to run, which may differ from those saved.
            options: Opaque = 7,
            /// What they run.
            summary: Box<StartSummary> = 8,
            /// Whether the owner must agree first.
            needs_owner: bool = 9,
        }
    }
}
