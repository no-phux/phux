//! What a client can ask of the machine a server runs on.
//!
//! These are methods of [`Target::Host`](super::Target::Host). They need no
//! block, but for [`SEARCH`]: one only tells which folder it is in, whatever kind
//! it is. Each but [`KEEP_AWAKE`], [`RELOAD`], [`SSH_REPLY`] and [`UPGRADE`] only reads, and is asked in
//! [`JSON`]. All but [`SEARCH`] take
//! `Input`, for they show what no pane does: a client that only looks gets none.

use bytes::{Bytes, BytesMut};
use serde::{Deserialize, Serialize};

use super::{BlockKey, BlockRef};
use crate::checkout::CheckoutRequest;
use crate::forward::MAX_AGENT_MESSAGE_BYTES;
use crate::search::SearchQuery;
use crate::wire::decode::Decoder;
use crate::wire::encode::Encoder;
use crate::wire::frame::{FileChunk, FrameKind, MAX_FILE_UPLOAD_CHUNK, write_file_chunk};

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
/// The program that is installed now takes the place of the server, and what
/// runs goes on in it. Asked an [`UpgradeAsked`], it answers an
/// [`UpgradeAnswer`] in [`JSON`].
pub const UPGRADE: &str = "host.upgrade";
/// The server reads the person's config again. Asked `{}`, it answers a
/// [`Reloaded`] in [`JSON`]. A config that is wrong is refused, and the one
/// before goes on.
pub const RELOAD: &str = "host.reload";
/// Text in all that blocks still hold. Asked a [`SearchAsked`], it answers a
/// [`SearchPage`](crate::search::SearchPage) in [`JSON`]. What is no block, or
/// one that this client may not see, is left out without a word.
pub const SEARCH: &str = "host.search";
/// Which agents the person's shell would run. Asked `{}`, it answers their names
/// in [`JSON`].
pub const AGENTS: &str = "host.agents";

/// Whether the server keeps the computer awake. Asked `{}`, it answers in
/// [`JSON`] what 1.x publishes as `phux.keep-awake/v1`, or `null` when it is
/// off.
pub const AWAKE: &str = "host.awake";
/// Changes that until the server restarts, when the person's config counts
/// again. It is called, not read, with a [`KeepAwakeAsked`], and answers
/// `null`.
pub const KEEP_AWAKE: &str = "host.keep_awake";

/// What a program here asks of the ssh-agent on the client's own machine.
///
/// Whoever reads it offers that agent until it leaves; the last to offer is asked.
/// Asked `{}`, it answers in [`SSH_AGENT`] a request ([`ssh_asked_bytes`]), or no bytes
/// when none came for a while, and is then asked again.
pub const SSH_NEXT: &str = "host.ssh_next";
/// The agent's answer to such a request, in [`SSH_AGENT`]
/// ([`ssh_replied_bytes`]). It is called, and answers `null`.
pub const SSH_REPLY: &str = "host.ssh_reply";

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

/// A message of an ssh-agent, after what says to whom it belongs.
pub const SSH_AGENT: &str = "host.ssh-agent/1";

/// A request for an ssh-agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshAsked {
    /// The number that its answer names.
    pub id: u64,
    /// The key of the block it seems to come from.
    pub block: Option<[u8; 16]>,
    /// As ssh-agent has it, without its length.
    pub message: Bytes,
}

/// The number, the key or zeros, and the message.
#[must_use]
pub fn ssh_asked_bytes(asked: &SshAsked) -> Bytes {
    let block = asked.block.unwrap_or_default();
    [&asked.id.to_be_bytes(), &block[..], &asked.message[..]]
        .concat()
        .into()
}

/// What [`ssh_asked_bytes`] wrote.
#[must_use]
pub fn read_ssh_asked(bytes: &Bytes) -> Option<SshAsked> {
    let (id, rest) = bytes.split_first_chunk()?;
    let (block, _) = rest.split_first_chunk()?;
    Some(SshAsked {
        id: u64::from_be_bytes(*id),
        block: Some(*block).filter(|block| *block != [0; 16]),
        message: bytes.slice(24..),
    })
}

/// The number of the request, and what the agent answers to it.
#[must_use]
pub fn ssh_replied_bytes(id: u64, message: &[u8]) -> Bytes {
    [&id.to_be_bytes(), message].concat().into()
}

/// What [`ssh_replied_bytes`] wrote. An answer is never longer than ssh-agent's
/// own bound.
#[must_use]
pub fn read_ssh_replied(bytes: &[u8]) -> Option<(u64, Vec<u8>)> {
    let (id, message) = bytes.split_first_chunk()?;
    let fits = message.len() <= MAX_AGENT_MESSAGE_BYTES;
    fits.then(|| (u64::from_be_bytes(*id), message.to_vec()))
}

/// What [`CHECKOUT`] is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutAsked {
    /// The whole path of a folder anywhere in the checkout.
    pub folder: String,
    /// What to say of it. One that changes the checkout is refused.
    pub request: CheckoutRequest,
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

/// What [`RELOAD`] answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reloaded {
    /// The sections of the config that are not as they were.
    pub changed: Vec<String>,
    /// What only counts when the server starts again, a sentence for each.
    #[serde(default)]
    pub waiting: Vec<String>,
}

/// What [`UPGRADE`] is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeAsked {
    /// What may end with it, as a person was told.
    #[serde(default)]
    pub may_end: Vec<BlockKey>,
}

/// What [`UPGRADE`] answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeAnswer {
    /// It happens now. The connection ends, and the next one is to the new
    /// server, which has another `server` in its `HELLO_OK`. When it is
    /// still the same one, the upgrade failed at its end and nothing changed.
    pub began: bool,
    /// Why it did not begin: these would end, and not all of them may.
    #[serde(default)]
    pub ends: Vec<Ends>,
}

/// A block whose run can't go on in another server process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ends {
    /// Which.
    pub block: BlockKey,
    /// What it is called.
    pub name: String,
    /// Why not, for a person.
    pub why: String,
}

/// What [`SEARCH`] is asked. Its places are those of its `blocks`.
pub type SearchAsked = SearchQuery<BlockRef>;

/// What [`KEEP_AWAKE`] is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeepAwakeAsked {
    /// As `defaults.keep-awake` of the config has it.
    pub mode: String,
}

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

/// Read a piece written by [`piece_bytes`].
///
/// # Errors
///
/// The bytes are not one piece, or the piece is longer than one part.
pub fn read_piece(bytes: &[u8]) -> Result<FileChunk, String> {
    let mut dec = Decoder::new(bytes);
    let size = dec.read_u64_be().map_err(|why| why.to_string())?;
    let data = dec.read_bytes().map_err(|why| why.to_string())?;
    if data.len() > MAX_FILE_UPLOAD_CHUNK {
        return Err("a piece is longer than one part".to_owned());
    }
    let sha256 = dec
        .read_option("FileChunk.sha256", Decoder::read_array)
        .map_err(|why| why.to_string())?;
    if !dec.remaining().is_empty() {
        return Err("a piece has bytes left over".to_owned());
    }
    Ok(FileChunk {
        size,
        data: data.to_vec(),
        sha256,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "a round trip")]
mod tests {
    use super::{FileChunk, piece_bytes, read_piece};

    #[test]
    fn a_piece_reads_back() {
        let whole = FileChunk {
            size: 4,
            data: b"ab".to_vec(),
            sha256: Some([7; 32]),
        };
        let back = read_piece(&piece_bytes(&whole)).expect("a piece");
        assert_eq!(back, whole);
        let open = FileChunk {
            size: 4,
            data: b"ab".to_vec(),
            sha256: None,
        };
        assert_eq!(read_piece(&piece_bytes(&open)).expect("open"), open);
        assert!(read_piece(b"no").is_err());
    }
}
