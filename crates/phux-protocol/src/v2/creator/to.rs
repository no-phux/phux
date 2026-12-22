//! What a creator gets.

use super::{Announced, Standing};
use crate::v2::ask::Reply;
use crate::v2::client::Act;
use crate::v2::keys::{BlockKey, CreatorGeneration, OperationId, RunId};
use crate::v2::message::messages;
use crate::v2::names::{AskId, FlavorName};
use crate::v2::open::{Kept, Open};
use crate::v2::party::Attribution;
use crate::v2::status::Size;
use crate::v2::value::{Data, Opaque, Private, Text};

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
        }
        /// Start a block. Its place is already committed. The same block
        /// and run again is the same request.
        Start = 0xB5 "BLOCK_START" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
            /// The preset.
            flavor: FlavorName = 7,
            /// Its options.
            options: Opaque = 8,
            /// What it saved last time.
            saved: Option<Opaque> = 9,
            /// How large it is drawn, when known.
            size: Option<Size> = 10,
            /// The directory it was opened from.
            directory: Option<String> = 11,
            /// The default colors of whoever opened it.
            colors: Option<Opaque> = 12,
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
        /// Someone closed an announced block here. Nothing more about it is
        /// taken. It need not end.
        ClosedHere = 0xC4 "BLOCK_CLOSED" {
            /// The creator's generation.
            generation: CreatorGeneration = 4,
            /// The block.
            block: BlockKey = 5,
            /// Its run.
            run: RunId = 6,
        }
        /// Something it said was not taken: it named an old run, an output
        /// it did not declare, or a block that is not its own.
        NotTaken = 0xC5 "REFUSED" {
            /// The message's name.
            what: String = 7,
            /// Why.
            why: String = 8,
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
            /// How many more bytes of output, all of its blocks together.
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
        /// Stop a run.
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
            /// The saved options.
            options: Opaque = 8,
        }
    }
}
