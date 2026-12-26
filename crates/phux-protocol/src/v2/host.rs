//! What a client can ask of the machine a server runs on.
//!
//! These are methods of [`Target::Host`](super::Target::Host). They need no
//! block, but for [`SEARCH`]: one only tells which folder it is in, whatever kind
//! it is. Each only reads, and is asked in [`JSON`]. All but [`SEARCH`] take
//! `Input`, for they show what no pane does: a client that only looks gets none.

use bytes::{Bytes, BytesMut};
use serde::{Deserialize, Serialize};

use super::BlockRef;
use crate::approvals::Approval;
use crate::checkout::CheckoutRequest;
use crate::search::SearchQuery;
use crate::wire::encode::Encoder;
use crate::wire::frame::{FileChunk, FrameKind, write_file_chunk};

/// What Git knows of a folder. Asked a [`CheckoutAsked`], it answers a
/// [`CheckoutAnswer`](crate::checkout::CheckoutAnswer) in [`JSON`].
pub const CHECKOUT: &str = "host.checkout";
/// A piece of a file. Asked a [`FileAsked`], it answers in [`PIECE`].
pub const FILE: &str = "host.file";
/// The folders in one. Asked a [`FolderAsked`], it answers the 1.x message
/// `DIRECTORY_LISTING` in [`REPLY`].
pub const FOLDER: &str = "host.folder";
/// Paths that some letters fit. Asked a [`PathsAsked`], it answers the 1.x
/// message `PATH_RESULTS` in [`REPLY`].
pub const PATHS: &str = "host.paths";
/// Text in all that blocks still hold. Asked a [`SearchAsked`], it answers a
/// [`SearchPage`](crate::search::SearchPage) in [`JSON`]. What is no block, or
/// one that this client may not see, is left out without a word.
pub const SEARCH: &str = "host.search";
/// Which agents the person's shell would run. Asked `{}`, it answers their names
/// in [`JSON`].
pub const AGENTS: &str = "host.agents";

/// What waits until the owner says yes. Asked an [`ApprovalsAsked`], it answers
/// an [`ApprovalsAnswer`] in [`JSON`]. Only for the owner, here or on a device
/// of their own, as is [`APPROVE`].
pub const APPROVALS: &str = "host.approvals";
/// The owner decides one of them. Called with an [`ApproveAsked`], it answers
/// `null` once that is decided. Whoever asked hears what came of it.
pub const APPROVE: &str = "host.approve";

/// The method of a block that [`SEARCH`] reads it with.
///
/// A creator of any kind declares it on a flavor that has text. Asked a [`TextAsked`], it answers a
/// [`TextBlock`](crate::search::TextBlock) in [`JSON`], one without rows once
/// there are no older ones.
pub const TEXT: &str = "text";

/// How each is asked.
pub const JSON: &str = "host.json/1";
/// The fields of a 1.x message ([`reply_bytes`]).
pub const REPLY: &str = "host.reply/1";
/// A piece of a file, as 1.x has it ([`piece_bytes`]).
pub const PIECE: &str = "host.piece/1";

/// What [`CHECKOUT`] is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutAsked {
    /// The whole path of a folder anywhere in the checkout.
    pub folder: String,
    /// What to say of it. One that changes the checkout is refused.
    pub request: CheckoutRequest,
}

/// What [`APPROVALS`] is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalsAsked {
    /// The last [`ApprovalsAnswer::seen`]. The answer comes when the list is
    /// another, or after a minute. Without it, it comes at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<u64>,
}

/// What [`APPROVALS`] answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalsAnswer {
    /// Which list this is, until the server ends.
    pub seen: u64,
    /// The oldest first.
    pub approvals: Vec<Approval>,
}

/// What [`APPROVE`] is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApproveAsked {
    /// [`Approval::id`].
    pub id: String,
    /// Whether it may be done, once.
    pub approve: bool,
}

/// What [`FILE`] is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAsked {
    /// The whole path.
    pub path: String,
    /// The byte to begin at.
    pub offset: u64,
    /// The most bytes to answer with.
    pub max_bytes: u32,
}

/// What [`FOLDER`] is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderAsked {
    /// The folder. Empty is the home.
    pub path: String,
}

/// What [`PATHS`] is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathsAsked {
    /// The folder to look in.
    pub root: String,
    /// What to look for.
    pub query: String,
    /// Look beneath it too.
    pub recursive: bool,
}

/// What [`SEARCH`] is asked. Its places are those of its `blocks`.
pub type SearchAsked = SearchQuery<BlockRef>;

/// What [`TEXT`] is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextAsked {
    /// Rows to skip from the newest one.
    pub up: u32,
    /// [`TextBlock::last`](crate::search::TextBlock::last) when `up` was counted,
    /// so that rows added since are skipped too; 0 when it is counted now.
    pub then: u32,
}

/// The fields of a 1.x message, as [`REPLY`] has them.
#[must_use]
pub fn reply_bytes(message: &FrameKind) -> Bytes {
    // The length and the type go before them.
    const HEADER: usize = 5;
    let mut out = BytesMut::new();
    message.encode(&mut out);
    out.freeze().slice(HEADER..)
}

/// A piece of a file, as [`PIECE`] has it.
#[must_use]
pub fn piece_bytes(chunk: &FileChunk) -> Bytes {
    let mut out = BytesMut::new();
    write_file_chunk(chunk, &mut Encoder::new(&mut out));
    out.freeze()
}
