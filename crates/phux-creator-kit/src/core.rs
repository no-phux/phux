//! What the checks need of a core, so that the real server can be the one.

use std::collections::BTreeMap;

use phux_core::OperationId;
use phux_core::block::{
    Attribution, BlockKey, CreatorName, FlavorName, Model, Opaque, Outcome, RunId,
};
use phux_resource::creator::{
    Answer, AnswerVerdict, Ask, CallFailed, Cut, Input, InputVerdict, Local, LogRecord, OpenView,
    Refused, Review, Size, SnapshotValue, StartFailed, Status, Stop, Tag, ViewFailed,
};

use crate::link::Link;
use crate::subject::Form;

/// A core under test: [`crate::Host`], or a server with its registry.
///
/// A connection speaks JSON lines, whatever the server speaks elsewhere.
/// Everything awkward happens on the line, not here: the checks break it,
/// hold back credit and send commands that were overtaken by themselves. For
/// that to work a core says `refused` for every message it does not take.
///
/// Whoever asks here is trusted: the checks are about creators, so nothing
/// asks for permission.
pub trait Core: Clone + 'static {
    /// Connect a creator installed under `name`, and name the connection.
    fn connect(&self, name: &CreatorName, form: Form, link: Link) -> u64;

    /// Drop a connection without a word.
    fn cut(&self, connection: u64);

    /// Whether a connection is still up.
    fn is_connected(&self, connection: u64) -> bool;

    /// Replace the server process. Every connection is lost.
    fn restart(&self, how: Restart) -> Local<Result<(), Refused>>;

    /// What is stored.
    fn model(&self) -> Model;

    /// Everything that is written down, answers kept for retries included, to
    /// look for a name that should be gone.
    fn written(&self) -> String;

    /// How a run ended, also after its block is gone.
    fn ended(&self, block: BlockKey, run: RunId) -> Option<Outcome>;

    /// What a block last said, apart from its streams and logs.
    fn heard(&self, block: BlockKey) -> Heard;

    /// The records of a log. A number that is missing is a gap.
    fn log(&self, block: BlockKey, output: &Tag) -> Vec<LogRecord>;

    /// The number of a stream's last chunk, and every byte since it began.
    fn stream(&self, block: BlockKey, output: &Tag) -> (u64, Vec<u8>);

    /// Open a block and wait until it runs.
    fn open(
        &self,
        creator: &CreatorName,
        flavor: &FlavorName,
        options: Opaque,
        saved: Option<Opaque>,
    ) -> Local<Result<(BlockKey, RunId), StartFailed>>;

    /// Ask what saved options would run.
    fn review(
        &self,
        creator: &CreatorName,
        flavor: &FlavorName,
        saved: Opaque,
    ) -> Local<Result<Review, Refused>>;

    /// Use a method of a block, or of the creator itself: a read unless
    /// `operation` names a call.
    fn ask(
        &self,
        creator: &CreatorName,
        of: Option<BlockKey>,
        used: Use,
        operation: Option<OperationId>,
    ) -> Local<Result<Opaque, CallFailed>>;

    /// Answer a question.
    fn answer(&self, block: BlockKey, answer: Answer) -> Local<AnswerVerdict>;

    /// Send input. One with an operation is waited for.
    fn input(&self, block: BlockKey, input: Input) -> Local<Option<InputVerdict>>;

    /// Ask for a stream's picture.
    fn view(&self, block: BlockKey, view: OpenView) -> Local<Result<Cut, ViewFailed>>;

    /// Ask for what a later run would need.
    fn save(&self, block: BlockKey) -> Local<Result<Option<Opaque>, Refused>>;

    /// Set a size.
    fn resize(&self, block: BlockKey, size: Size);

    /// Ask a run to stop.
    fn stop(&self, block: BlockKey, how: Stop);

    /// Close a block for good, the way a person does.
    ///
    /// # Errors
    ///
    /// Why it stays.
    fn close(&self, block: BlockKey) -> Result<(), Refused>;

    /// Give a block a tab of its own, the way a person does.
    ///
    /// # Errors
    ///
    /// Why it stays where it was.
    fn place(&self, block: BlockKey) -> Result<(), Refused>;
}

/// What a new server process finds when it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restart {
    /// It took over from the old one: outputs were handed over.
    Upgrade,
    /// It has only what was stored.
    Cold,
}

/// One method to use, before core fills in the rest.
#[derive(Debug, Clone)]
pub struct Use {
    /// The method.
    pub method: Tag,
    /// Its arguments.
    pub args: Opaque,
    /// Who asks, as core would say it.
    pub from: Attribution,
}

/// What a block last said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Heard {
    /// Its status.
    pub status: Status,
    /// Its open questions.
    pub asks: Vec<Ask>,
    /// The newest value of each snapshot.
    pub snapshots: BTreeMap<Tag, SnapshotValue>,
    /// What it asked to be kept.
    pub kept: Option<Opaque>,
}
