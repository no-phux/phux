//! What a client can ask of the machine a server runs on.
//!
//! These are methods of [`Target::Host`](super::Target::Host). They need no
//! block, but for [`REVIEW`] and [`SEARCH`]: one only tells which folder it is in, whatever kind
//! it is, and what is about the [`clipboard`] and [`one_attach`]. Each other one but [`KEEP_AWAKE`], [`PUT`], [`RELOAD`], [`RETURNS`], [`SSH_REPLY`] and
//! [`UPGRADE`] only reads, and all but [`PUT`] are asked in [`JSON`]. All but [`SEARCH`] and
//! [`AWAKE`] take `Input` or more, for they show what no pane does: a client that
//! only looks gets none.

use bytes::{Bytes, BytesMut};
use serde::{Deserialize, Serialize};

use super::{BlockKey, BlockRef, HostView, Revision};
use crate::approvals::Approval;
use crate::checkout::CheckoutRequest;
use crate::forward::MAX_AGENT_MESSAGE_BYTES;
use crate::search::SearchQuery;
use crate::wire::decode::Decoder;
use crate::wire::encode::Encoder;
use crate::wire::frame::{FileChunk, FrameKind, MAX_FILE_UPLOAD_CHUNK, write_file_chunk};

pub mod clipboard;
pub mod find;
pub mod one_attach;
pub mod open;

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
/// [`Reloaded`] in [`JSON`], and starts and stops what plugins run beside it.
/// A config that is wrong is refused, and the one before goes on.
///
/// Whoever sees all of the host hears of it as a changed
/// [`Data`](super::Change::Data) of the host under `phux.config.reload/v1`,
/// which nobody can read, and reads its own files again.
pub const RELOAD: &str = "host.reload";
/// The server is about to be ended, and started again right after. Called with
/// `{}`, it answers `null`. An end that follows soon tells the clients to
/// wait for the next one.
pub const RETURNS: &str = "host.returns";
/// What a block that does not run would run if it were started now.
///
/// A person reads it before they agree to it. Asked a [`ReviewAsked`], it answers a
/// [`Reviewed`] in [`JSON`]. As a command line may hold a secret, it is only
/// for who may do everything, like [`RELOAD`] and [`UPGRADE`].
pub const REVIEW: &str = "host.review";
/// Text in all that blocks still hold. Asked a [`SearchAsked`], it answers a
/// [`SearchPage`](crate::search::SearchPage) in [`JSON`]. What is no block, or
/// one that this client may not see, is left out without a word.
pub const SEARCH: &str = "host.search";
/// Which agents the person's shell would run. Asked `{}`, it answers their names
/// in [`JSON`].
pub const AGENTS: &str = "host.agents";

/// Where to say how much waits for the person while the app that asks is closed.
///
/// Called with an [`AwayAsked`], it answers `null`. From when that connection is
/// gone, the server posts each change of two counts there, as 1.x does for
/// `phux.live/v1`: what waits and what works. It is only for the owner's own
/// devices, and ends with the record of the one that asked.
pub const AWAY: &str = "host.away";

/// What works on this computer, and what mends the rest. Asked `{}`, it answers
/// in [`JSON`] the `checklist` of `phux doctor --json` run there.
pub const CHECKLIST: &str = "host.checklist";

/// What macOS lets this server do, and so each program that it starts.
///
/// Asked `{}`, it answers in [`JSON`] what `phux server permissions --json` says,
/// but for its `bundle`. Only who may do everything here may ask it.
pub const PERMISSIONS: &str = "host.permissions";

/// How the audit log goes. Asked `{}`, it answers an [`Audited`] in [`JSON`].
/// Only who may do everything here may ask it.
pub const AUDIT: &str = "host.audit";

/// The computers that are linked here, and what runs on each. Asked `{}`, it
/// answers a list of [`Computer`] in [`JSON`].
pub const COMPUTERS: &str = "host.computers";
/// Where the server is reached from elsewhere. Asked `{}`, it answers a
/// [`RemoteListenersReport`](crate::wire::RemoteListenersReport) in [`JSON`].
pub const LISTENERS: &str = "host.listeners";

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
/// The method of a block that looks through itself and shows the match, asked a
/// [`find::Asked`].
pub const FIND: &str = "find";

/// How each is asked.
pub const JSON: &str = "host.json/1";
/// The fields of a 1.x message ([`reply_bytes`]).
pub const REPLY: &str = "host.reply/1";
/// A piece of a file, as 1.x has it ([`piece_bytes`]).
pub const PIECE: &str = "host.piece/1";
/// A piece of a file for the machine, which chooses the path.
///
/// Asked a [`Put`] in [`PUT_PIECE`], it answers the 1.x message with `FileUploadAck` in
/// [`REPLY`]. The digest is the whole file's, and only the last piece has one.
pub const PUT: &str = "host.put";
/// One piece of [`PUT`], as [`put_bytes`] writes it.
pub const PUT_PIECE: &str = "host.put/1";
/// The most bytes one [`Put`] may carry. A file is several of these.
pub const MAX_PUT: usize = 1024 * 1024;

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

/// What [`AWAY`] is asked. It holds a secret, so it is never printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwayAsked {
    /// Names the device, in 1 to 64 letters, digits, `-` and `_`. Asked again, it
    /// replaces what that one asked before.
    pub device: String,
    /// The `gateway`, `grant` and `host` that 1.x takes. Absent: no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<serde_json::Value>,
}

impl std::fmt::Debug for AwayAsked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AwayAsked(..)")
    }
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

/// One of [`COMPUTERS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Computer {
    /// What it is called here.
    pub name: String,
    /// What it has, unless it is away.
    pub view: Option<HostView>,
    /// Why it is, for a person.
    pub why: Option<String>,
}

/// What [`REVIEW`] is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewAsked {
    /// Which.
    pub block: BlockKey,
}

/// What [`REVIEW`] answers. All text in it is as it was saved: escape it before
/// it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewed {
    /// The program and its arguments. None for a shell, and for what is not a
    /// program.
    #[serde(default)]
    pub argv: Vec<String>,
    /// The folder.
    #[serde(default)]
    pub directory: Option<String>,
    /// The names of the variables it gets, never their values.
    #[serde(default)]
    pub env_names: Vec<String>,
    /// What else to know first, in one line.
    #[serde(default)]
    pub note: Option<String>,
    /// The rest of it, a line for each thing: what the note leaves out, and what
    /// the environment is set to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<String>,
    /// Whether `whole` was too long to read and is cut. It says so too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_cut: bool,
    /// It only runs again when the owner says so.
    pub needs_owner: bool,
    /// Whether whoever asked may say so. A program in a block may not.
    pub may_agree: bool,
    /// Why whoever asked may not, when a person can do something about it: text
    /// for the person, which says what. A program does not read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
    /// The revision of the block that was looked at.
    pub revision: Revision,
    /// SHA-256 of the options that would be started. `run_again` with it and
    /// without options starts these and nothing else.
    #[serde(with = "super::digest")]
    pub options_digest: [u8; 32],
}

/// What [`SEARCH`] is asked. Its places are those of its `blocks`.
pub type SearchAsked = SearchQuery<BlockRef>;

/// What [`AUDIT`] answers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Audited {
    /// Records that could not be written since the server started.
    #[serde(default)]
    pub failures: u64,
}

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

/// One piece of a file handed to the machine.
///
/// The server chooses the path. `sha256` is the whole file's, and only the
/// last piece carries it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Put {
    /// The id the client keeps across a reconnect. Not the path.
    pub upload_id: [u8; 16],
    /// The byte this piece begins at.
    pub offset: u64,
    /// The extension, without a dot.
    pub extension: String,
    /// The bytes. A view of what was asked, not a copy.
    pub data: Bytes,
    /// The whole file's SHA-256, on the last piece alone.
    pub sha256: Option<[u8; 32]>,
}

/// A piece of an upload, as [`PUT_PIECE`] has it.
#[must_use]
pub fn put_bytes(put: &Put) -> Bytes {
    let mut out = BytesMut::new();
    let mut enc = Encoder::new(&mut out);
    enc.write_raw(&put.upload_id);
    enc.write_u64_be(put.offset);
    enc.write_str(&put.extension);
    enc.write_bytes(&put.data);
    enc.write_option(put.sha256.as_ref(), |enc, digest| {
        enc.write_raw(digest);
    });
    out.freeze()
}

/// What [`put_bytes`] wrote. `data` is a view of `bytes`, not a copy.
///
/// # Errors
///
/// The bytes are not one piece, a piece is longer than [`MAX_PUT`], or bytes
/// are left over.
pub fn read_put(bytes: &Bytes) -> Result<Put, String> {
    let mut dec = Decoder::on_shared(bytes, None);
    let upload_id = dec.read_array().map_err(|why| why.to_string())?;
    let offset = dec.read_u64_be().map_err(|why| why.to_string())?;
    let extension = dec.read_str().map_err(|why| why.to_string())?.to_owned();
    let data = dec.read_bytes().map_err(|why| why.to_string())?;
    if data.len() > MAX_PUT {
        return Err("a piece is longer than one part".to_owned());
    }
    let data = dec.share_exact(data);
    let sha256 = dec
        .read_option("Put.sha256", Decoder::read_array)
        .map_err(|why| why.to_string())?;
    if !dec.remaining().is_empty() {
        return Err("a piece has bytes left over".to_owned());
    }
    Ok(Put {
        upload_id,
        offset,
        extension,
        data,
        sha256,
    })
}

/// What [`reply_bytes`] wrote, once the type byte it stripped is put back.
///
/// # Errors
///
/// The bytes are not that one message, or bytes are left over.
pub fn read_reply(type_byte: u8, bytes: &[u8]) -> Result<FrameKind, String> {
    let body = bytes.len().saturating_add(1);
    let length = u32::try_from(body).map_err(|_| "a reply is too long".to_owned())?;
    let mut frame = Vec::with_capacity(4 + body);
    frame.extend_from_slice(&length.to_be_bytes());
    frame.push(type_byte);
    frame.extend_from_slice(bytes);
    let (message, rest) = FrameKind::decode(&frame).map_err(|why| why.to_string())?;
    if !rest.is_empty() {
        return Err("a reply has bytes left over".to_owned());
    }
    Ok(message)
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
mod tests;
