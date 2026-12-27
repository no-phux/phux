//! What is asked of a share and what it answers.
//!
//! Everything is JSON ([`JSON`]) but where a file goes with it. Then it is one
//! line of JSON, and after its line feed the bytes as they are
//! ([`WITH_BYTES`]).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Who makes shares.
pub const CREATOR: &str = "phux.share";
/// What it makes.
pub const FLAVOR: &str = "folder";
/// JSON alone.
pub const JSON: &str = "application/json";
/// A line of JSON, and then bytes.
pub const WITH_BYTES: &str = "phux.share.bytes/1";

/// Asked a [`Path`], it answers a [`Listing`].
pub const LIST: &str = "share.list";
/// Asked a [`Path`], it answers a [`Version`] with the bytes.
pub const READ: &str = "share.read";
/// Asked a [`Grep`], it answers [`Hits`].
pub const GREP: &str = "share.grep";
/// Asked a [`Since`], it answers [`News`].
pub const CHANGES: &str = "share.changes";
/// Asked a [`Write`] with the bytes, it answers [`Done`].
pub const WRITE: &str = "share.write";
/// Asked an [`Edit`], it answers [`Done`].
pub const EDIT: &str = "share.edit";
/// Asked a [`Move`], it answers [`Done`].
pub const MOVE: &str = "share.move";
/// Asked a [`Remove`], it answers [`Done`].
pub const REMOVE: &str = "share.remove";
/// Asked a [`Path`], it answers [`Done`].
pub const RESTORE: &str = "share.restore";

/// The most bytes of one file that is read or written.
pub const MOST_BYTES: u64 = 8 * 1024 * 1024;
/// The most names of one folder that are listed.
pub const MOST_NAMES: usize = 5000;
/// The longest that [`CHANGES`] waits.
pub const LONGEST_WAIT_SECS: u32 = 60;

/// How a share is opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    /// The whole path of the folder.
    pub folder: String,
    /// The one file in it that is shared. Without it, all of the folder is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<String>,
    /// Names that are not shared, wherever they are in it. Without it, those
    /// of [`DEFAULT_EXCLUDES`](phux_protocol::share::path::DEFAULT_EXCLUDES).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leave_out: Option<Vec<String>>,
}

/// A path in the share. Empty is the share itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Path {
    /// It.
    #[serde(default)]
    pub path: String,
}

/// What must be true of a file for it to be changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Base {
    /// Nothing.
    #[default]
    Any,
    /// There is none.
    Absent,
    /// It is this [`Version::version`].
    Is(String),
}

/// See [`WRITE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Write {
    /// Which file.
    pub path: String,
    /// See [`Base`].
    #[serde(default)]
    pub base: Base,
}

/// See [`EDIT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    /// Which file.
    pub path: String,
    /// Text that is in it exactly once.
    pub old: String,
    /// What takes its place.
    pub new: String,
    /// See [`Base`].
    #[serde(default)]
    pub base: Base,
}

/// See [`MOVE`]. Nothing may be at `to`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    /// Which file.
    pub from: String,
    /// Where to.
    pub to: String,
    /// See [`Base`], of the file at `from`.
    #[serde(default)]
    pub base: Base,
}

/// See [`REMOVE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remove {
    /// Which file.
    pub path: String,
    /// See [`Base`].
    #[serde(default)]
    pub base: Base,
}

/// See [`GREP`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grep {
    /// The folder or the file to look in. Empty is all.
    pub path: String,
    /// What to look for: a regular expression.
    pub pattern: String,
    /// It is plain text instead.
    pub fixed: bool,
    /// How many lines around each hit come with it.
    pub context: u32,
}

/// See [`CHANGES`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Since {
    /// [`News::next`] of the last answer. Zero is from the oldest there is.
    pub after: u64,
    /// How long to wait for one when there is none.
    pub wait_secs: u32,
}

/// What a name in a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// A link. It is shown and never followed.
    Link,
}

/// A name in a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// It, without the folder.
    pub name: String,
    /// What it is.
    pub kind: Kind,
    /// Its bytes, of a file.
    pub size: u64,
}

/// See [`LIST`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    /// By name.
    pub entries: Vec<Entry>,
    /// There are more than [`MOST_NAMES`].
    pub more: bool,
}

/// A file as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// The SHA-256 of its bytes, in hex.
    pub version: String,
    /// How many there are.
    pub size: u64,
}

/// What became of a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Done {
    /// It is done. The file as it is now, unless it was removed.
    Done(Option<Version>),
    /// Nothing was done, for the file is not what [`Base`] says. The file as it
    /// is, if there is one.
    Changed(Option<Version>),
}

/// One line that fits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hit {
    /// The file.
    pub path: String,
    /// The number of the line, from 1.
    pub line: u64,
    /// The line, with those around it.
    pub text: String,
}

/// See [`GREP`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hits {
    /// In the order of the files.
    pub hits: Vec<Hit>,
    /// Not everything was looked through, or not every hit is here.
    pub more: bool,
}

/// What happened to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// It is new.
    Created,
    /// It has other bytes.
    Written,
    /// It is gone.
    Removed,
}

/// One change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// Each is higher than the one before, also after a restart.
    pub number: u64,
    /// The file.
    pub path: String,
    /// What happened to it.
    pub what: What,
    /// The file after it, when phux changed it.
    pub now: Option<Version>,
    /// Who did it, for the owner to read. None from outside of phux, and none
    /// for anybody else.
    pub by: Option<String>,
    /// When, in milliseconds since 1970.
    pub at: u64,
}

/// See [`CHANGES`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    /// The oldest first.
    pub changes: Vec<Change>,
    /// What to ask with next time.
    pub next: u64,
    /// Some before these are not kept any more. Read the files again.
    pub missed: bool,
}

/// A line of JSON and the bytes after it.
///
/// # Errors
///
/// `value` can't be JSON.
pub fn with_bytes(value: &impl Serialize, bytes: &[u8]) -> Result<Vec<u8>, serde_json::Error> {
    let mut out = serde_json::to_vec(value)?;
    out.reserve_exact(1 + bytes.len());
    out.push(b'\n');
    out.extend_from_slice(bytes);
    Ok(out)
}

/// What [`with_bytes`] wrote.
///
/// # Errors
///
/// In words, what is wrong with it.
pub fn split_bytes<T: DeserializeOwned>(said: &[u8]) -> Result<(T, &[u8]), String> {
    let end = said.iter().position(|byte| *byte == b'\n');
    let end = end.ok_or("there is no line before the bytes")?;
    let value = serde_json::from_slice(&said[..end]).map_err(|why| why.to_string())?;
    Ok((value, &said[end + 1..]))
}
