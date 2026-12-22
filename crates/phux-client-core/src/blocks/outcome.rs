//! What became of something a client asked for.

use phux_core::block::{Alias, BlockKey, BlockRef, RunId, TabKey};
use phux_core::{OperationId, SessionKey, Stamp};

use super::live::ClientRef;

/// What became of one request or answer. There is exactly one for each that
/// was sent, unless the connection ends first; then an adapter asks for it
/// again or says [`NotDone::Unknown`].
///
/// It may come before or after the [`super::Update`] it caused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The request.
    pub operation: OperationId,
    /// What became of it.
    pub result: Result<Done, NotDone>,
}

/// What a request did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Done {
    /// The session it made, found or changed.
    pub session: Option<SessionKey>,
    /// The tabs it made.
    pub tabs: Vec<TabKey>,
    /// The blocks it made or found, in the order it named them.
    pub blocks: Vec<Made>,
    /// The close it began, if that can still be undone.
    pub closing: Option<Closing>,
    /// Each session it changed, and that session's
    /// [`super::SessionView::view`] after it.
    pub views: Vec<(SessionKey, u64)>,
}

/// One block a request made or found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Made {
    /// The block.
    pub block: BlockKey,
    /// Its short number.
    pub alias: Alias,
    /// Its run, if it was started.
    pub run: Option<RunId>,
}

/// A close that can still be undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closing {
    /// What to name in [`super::Request::undo_close`]. It may be an earlier
    /// request, when the same thing was closing already.
    pub close: OperationId,
    /// Until when.
    pub until: Stamp,
}

/// Why a request was not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotDone {
    /// Nothing was tried and nothing happened.
    Refused(Box<Refused>),
    /// It was tried and did not work.
    Failed(Box<Refused>),
    /// Nobody can say whether it happened. Never ask again for what must not
    /// happen twice.
    Unknown,
}

/// What a server says about something it did not do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refused {
    /// A stable word for a program, such as `tab_locked`. More are added; one
    /// not known is still a refusal. `too_late` is an answer to a question
    /// that no longer waits.
    pub reason: String,
    /// What to tell a person.
    pub message: String,
    /// The blocks in the way, or that it could have meant.
    pub blocks: Vec<BlockRef>,
    /// The tabs in the way.
    pub tabs: Vec<TabKey>,
    /// Who holds what was asked for.
    pub held_by: Option<ClientRef>,
    /// When trying the same thing again may work.
    pub again_in_ms: Option<u32>,
}
