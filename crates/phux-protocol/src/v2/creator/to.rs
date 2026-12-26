//! What a creator gets.

use super::{Announced, Contributed, GoneWhy, RunAnswer, Standing};
use crate::v2::ask::Reply;
use crate::v2::client::Act;
use crate::v2::keys::{BlockKey, CreatorGeneration, OperationId, RunId};
use crate::v2::message::messages;
use crate::v2::names::{AskId, ExternalId, FlavorName};
use crate::v2::open::{Kept, Open};
use crate::v2::party::Attribution;
use crate::v2::status::{Scale, Size};
use crate::v2::value::{Data, Opaque, Private, Secret, Text};

messages! {
    /// A message from the server to a creator.
    pub enum ToCreator {
        /// It is registered.
        Ready = 0xB4 "CREATOR_READY" {
            /// The request.
            request_id: u32 = 1,
            /// Its generation, already stored. Every message it sends names
            /// it.
            generation: CreatorGeneration = 4,
            /// The limits it is held to, and what it is on record for.
            standing: Box<Standing> = 7,
            /// What its successor says to be recognized. The same for every
            /// registration that goes on from the first, so losing this
            /// message loses nothing.
            proof: Secret = 8,
        }
        /// Its own successor registered, and the connection ends. Whoever
        /// reads this must let go of its runs, which the successor has, and
        /// not register again by itself: a person has to know.
        Replaced = 0xC6 "CREATOR_REPLACED" {}
        /// Start a block. Its place is already committed. Never sent before
        /// the creator's `LIST_DONE`.
        ///
        /// The same block and run again is the same request: the first one may
        /// never have arrived. So a creator notes both before it starts
        /// anything, and never starts the same two twice. Said again by a
        /// server that restarted, it has no size, directory or colors, which
        /// are not stored, and another way in, which replaces the first.
        Start = 0xB5 "BLOCK_START" => "BLOCK_STARTED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The preset: always one the creator declared.
            flavor: FlavorName = 7,
            /// Its options.
            options: Opaque = 8,
            /// What it saved last time.
            saved: Option<Box<Opaque>> = 9,
            /// How large it is drawn, when known.
            size: Option<Size> = 10,
            /// The directory it was opened from.
            directory: Option<String> = 11,
            /// The default colors of whoever opened it.
            colors: Option<Box<Opaque>> = 12,
            /// The plugin's preset it was asked for by, when that stands on
            /// `flavor`. To show; `flavor` and `options` say everything.
            contributed: Option<Box<Kept<Contributed>>> = 13,
            /// The path of a socket made for this run: its own way into phux.
            /// Whoever comes in by it is this block. It goes to the one
            /// program and into nothing else.
            socket: Option<Data> = 14,
            /// What proves the caller on a socket others use too.
            token: Option<Secret> = 16,
            /// The display's density.
            scale: Scale = 17,
        }
        /// What an announcement came to.
        Announcement = 0xB6 "BLOCK_ANNOUNCED" {
            /// The request.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// What.
            answer: Box<Open<Announced>> = 7,
        }
        /// The block is gone, and its run is not over.
        ///
        /// The answer is `BLOCK_ENDED`; for something the creator announced
        /// and lets go on, `BLOCK_WITHDRAW`, as archived when it may still be
        /// named and as not shared when it must be forgotten; for a run it knows nothing of,
        /// `BLOCK_LOST`. The server says it again after every registration
        /// until one of them comes.
        ClosedHere = 0xC4 "BLOCK_CLOSED" => "BLOCK_ENDED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// Why it is gone.
            why: Box<Open<GoneWhy>> = 7,
            /// Ask the run to end first, and wait this long. Absent: end it
            /// now.
            within_ms: Option<u32> = 8,
        }
        /// What became of a `RUN_RESUMED`. Every one gets this.
        RunAnswered = 0xC7 "RUN_ANSWERED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// What.
            answer: Box<Open<RunAnswer>> = 7,
        }
        /// Whoever held a run that this creator was refused is gone. It may
        /// resume or announce it again.
        Released = 0xC8 "BLOCK_RELEASED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The creator's own id for it, if it was announced.
            external: Option<ExternalId> = 7,
        }
        /// Something it said was not taken: it named an old run, an output
        /// it did not declare, or a block that is not its own.
        NotTaken = 0xC5 "REFUSED" {
            /// The request it answered.
            request_id: Option<u32> = 1,
            /// The block it named.
            block: Option<BlockKey> = 5,
            /// The run it named.
            run: Option<RunId> = 6,
            /// The message's name.
            what: String = 7,
            /// Why.
            why: String = 8,
            /// The creator's own id it named.
            external: Option<ExternalId> = 9,
        }
        /// Input for a block.
        BlockInput = 0xB7 "BLOCK_INPUT" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// What kind of input it is.
            act: Act = 8,
            /// The format it is in.
            format: Text = 9,
            /// The input.
            bytes: Data = 10,
            /// Names it, when whoever sent it waits for the outcome.
            operation: Option<OperationId> = 11,
            /// Only if nobody typed for this long.
            quiet_ms: Option<u32> = 12,
            /// Only while the program of this name reads there.
            for_reader: Option<String> = 13,
        }
        /// A block is drawn at another size.
        BlockResize = 0xB8 "BLOCK_RESIZE" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The size.
            size: Size = 7,
            /// The display's density.
            scale: Scale = 8,
        }
        /// Whether anyone looks at an output.
        OutputWatched = 0xC9 "BLOCK_WATCHED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The output's declared name.
            output: String = 7,
            /// Whether.
            watched: bool = 8,
        }
        /// Run a method that only reads.
        MethodRead = 0xB9 "BLOCK_READ" => "BLOCK_RESULT" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block. Absent: the creator itself is asked.
            block: Option<BlockKey> = 5,
            /// Its run.
            run: Option<RunId> = 6,
            /// The method's declared name.
            method: String = 7,
            /// Its arguments.
            args: Opaque = 8,
            /// Who asks, and how the server knows.
            by: Box<Kept<Attribution>> = 9,
            /// How long the caller waits.
            within_ms: Option<u32> = 10,
        }
        /// Run a method that may change something.
        MethodCall = 0xBA "BLOCK_CALL" => "BLOCK_RESULT" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block. Absent: the creator itself is asked.
            block: Option<BlockKey> = 5,
            /// Its run.
            run: Option<RunId> = 6,
            /// The method's declared name.
            method: String = 7,
            /// Its arguments.
            args: Opaque = 8,
            /// Who asks, and how the server knows.
            by: Box<Kept<Attribution>> = 9,
            /// How long the caller waits.
            within_ms: Option<u32> = 10,
            /// Names the request. The same one again must not act twice.
            operation: OperationId = 11,
        }
        /// Someone watches a stream. Send a picture to start from.
        View = 0xBB "BLOCK_VIEW" => "BLOCK_CUT" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The output's declared name.
            output: String = 7,
            /// The formats that can be drawn there, best first.
            formats: Vec<String> = 8,
            /// How large it is drawn there.
            size: Option<Size> = 9,
        }
        /// Room for more output.
        Credit = 0xBC "CREDIT" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// How many more bytes ([`super::Limits::credit`]).
            bytes: u64 = 7,
        }
        /// Someone answered a question.
        AnswerGiven = 0xBD "BLOCK_ANSWER" => "ANSWER_TAKEN" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The question.
            ask: AskId = 7,
            /// The revision of it that was answered.
            revision: u64 = 8,
            /// Names the answer.
            operation: OperationId = 9,
            /// Who answered, and how the server knows.
            by: Box<Kept<Attribution>> = 10,
            /// The answer.
            reply: Box<Private<Open<Reply>>> = 11,
        }
        /// Say what a block needs to start again as it is now.
        Save = 0xBE "BLOCK_SAVE" => "BLOCK_SAVED" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
        }
        /// Stop a run. Also sent when the server stops for good; one that only
        /// makes way for another says nothing, and the connection drops.
        Stop = 0xBF "BLOCK_STOP" => "BLOCK_ENDED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// Ask first, and wait this long. Absent: now.
            within_ms: Option<u32> = 7,
        }
        /// Judge saved options before they run again. Start nothing.
        Review = 0xC3 "REVIEW_START" => "START_REVIEW" {
            /// Echoed in the answer.
            request_id: u32 = 1,
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The preset.
            flavor: FlavorName = 7,
            /// How it is started.
            options: Opaque = 8,
            /// What an earlier run of it left with `BLOCK_KEEP`. It may say how to
            /// go on.
            saved: Option<Box<Opaque>> = 9,
        }
    }
}
