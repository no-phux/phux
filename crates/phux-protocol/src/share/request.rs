//! JSON bodies of `SHARE`.

use serde::{Deserialize, Serialize};

/// Most bytes of file content one request carries.
pub const MAX_SHARE_DATA: usize = 64 * 1024;
/// Most bytes one share file may hold.
pub const MAX_SHARE_FILE: u64 = 8 * 1024 * 1024;
/// Most bytes of encoded [`ShareRequest`](super::ShareRequest).
pub const MAX_SHARE_REQUEST_BYTES: usize = 1024 * 1024;
/// Most directory entries one `ls` returns.
pub const MAX_SHARE_LIST: usize = 5000;
/// Most match text one `grep` returns.
pub const MAX_GREP_OUTPUT: usize = 1024 * 1024;
/// Most matching lines one `grep` returns.
pub const MAX_GREP_MATCHES: usize = 10_000;
/// Most context lines `grep` keeps on either side of a match.
pub const MAX_GREP_CONTEXT: u32 = 32;

/// One share operation. `end` defaults to true, so a write that omits it
/// publishes. A write with `end: false` only appends to the staged bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShareRequest {
    /// Bytes of one file, from `offset`, at most `max`.
    Read {
        /// Share-relative path.
        path: String,
        /// First byte to return.
        #[serde(default)]
        offset: u64,
        /// Most bytes to return.
        max: u32,
    },
    /// Replace a file, or stage a chunk of one.
    Write {
        /// Share-relative path.
        path: String,
        /// Refuse when the name already exists.
        #[serde(default)]
        if_absent: bool,
        /// When set, a repeat of the same key and the same request returns
        /// the first answer. A different request with the same key is refused.
        #[serde(default)]
        idempotency_key: Option<String>,
        /// Where `data` sits in the file. Zero starts the file over.
        #[serde(default)]
        offset: u64,
        /// This chunk. At most [`MAX_SHARE_DATA`] bytes.
        #[serde(default)]
        data: Vec<u8>,
        /// Publish the staged bytes. Defaults to true.
        #[serde(default = "published")]
        end: bool,
        /// Publish only when the file's revision is this. A missing file is
        /// revision 0. Omitted, the write is not conditional.
        #[serde(default)]
        base_rev: Option<u64>,
    },
    /// Replace the one occurrence of `old` with `new`.
    Edit {
        /// Share-relative path.
        path: String,
        /// Bytes that must occur once in the file.
        old: Vec<u8>,
        /// Bytes that replace that occurrence.
        new: Vec<u8>,
        /// Edit only when the file's revision is this.
        #[serde(default)]
        base_rev: Option<u64>,
    },
    /// Names in `prefix`, or the share root when `prefix` is empty.
    Ls {
        /// Share-relative directory. Empty is the root.
        #[serde(default)]
        prefix: String,
    },
    /// Remove one file. A directory is refused.
    Rm {
        /// Share-relative path.
        path: String,
        /// Remove only when the file's revision is this. Omitted, the
        /// removal is not conditional.
        #[serde(default)]
        base_rev: Option<u64>,
    },
    /// Move one file. Both paths are share-relative.
    Mv {
        /// Path to move.
        from: String,
        /// Path to move it to.
        to: String,
        /// Move only when the source revision is this. Omitted, the source
        /// is taken as it is.
        #[serde(default)]
        from_rev: Option<u64>,
        /// Move only when the destination revision is this. A missing
        /// destination is revision 0. Omitted, the destination must be absent.
        #[serde(default)]
        to_rev: Option<u64>,
    },
    /// Search file bytes under `prefix`.
    Grep {
        /// Share-relative directory, or one file. Empty is the share root.
        #[serde(default)]
        prefix: String,
        /// Pattern. Empty is refused. Compiled as a regex unless `fixed`.
        pattern: String,
        /// Match `pattern` as text, not as a regex.
        #[serde(default)]
        fixed: bool,
        /// Lines to keep before and after a matching line.
        #[serde(default)]
        context: u32,
        /// Most matching lines to return. Zero means [`MAX_GREP_MATCHES`].
        #[serde(default)]
        max_matches: u32,
        /// Search files larger than [`MAX_SHARE_FILE`].
        #[serde(default)]
        all: bool,
    },
}

const fn published() -> bool {
    true
}

/// One name from `ls`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareEntry {
    /// The entry's name, not a path.
    pub name: String,
    /// The entry is a directory.
    pub directory: bool,
    /// Byte size of a file. Zero for a directory.
    pub size: u64,
    /// Revision of a file this share has recorded. Zero when it has none.
    pub rev: u64,
}

/// One matching line from `grep`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrepHit {
    /// Share-relative path.
    pub path: String,
    /// 1-based line number of the match.
    pub line: u64,
    /// The matching line, then any context lines, separated by `\n`.
    pub text: String,
}

/// The server's answer, JSON in `CommandValue::Json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ShareAnswer {
    /// A slice of a file.
    Read {
        /// The file's revision.
        rev: u64,
        /// Hex SHA-256 of the whole file.
        sha256: String,
        /// Whole-file size.
        size: u64,
        /// The offset the slice starts at.
        offset: u64,
        /// The slice.
        data: Vec<u8>,
    },
    /// A write. `staged` is true until `end` publishes it.
    Write {
        /// Published revision. Zero while staged.
        rev: u64,
        /// Hex SHA-256 once published. Empty while staged.
        sha256: String,
        /// Bytes staged or published.
        size: u64,
        /// The share's sequence. Unchanged while staged.
        seq: u64,
        /// True when the bytes are not the file yet.
        staged: bool,
    },
    /// An edit that published.
    Edited {
        /// The path that was edited.
        path: String,
        /// The revision after the edit.
        rev: u64,
        /// Hex SHA-256 of the file after the edit.
        sha256: String,
        /// Byte size after the edit.
        size: u64,
        /// The share's sequence after the edit.
        seq: u64,
    },
    /// A directory listing.
    Ls {
        /// The prefix that was listed.
        prefix: String,
        /// Entries, in directory order, capped at [`MAX_SHARE_LIST`].
        entries: Vec<ShareEntry>,
    },
    /// A removed file.
    Removed {
        /// The path that was removed.
        path: String,
        /// The share's sequence after the removal.
        seq: u64,
    },
    /// A moved file.
    Moved {
        /// The path it moved from.
        from: String,
        /// The path it moved to.
        to: String,
        /// The destination's revision.
        rev: u64,
        /// Hex SHA-256 of the file.
        sha256: String,
        /// The share's sequence after the move.
        seq: u64,
    },
    /// Matches from `grep`.
    Grep {
        /// Matching lines, in walk order.
        matches: Vec<GrepHit>,
        /// True when a match cap or the output cap stopped the walk.
        truncated: bool,
    },
    /// The operation did not happen.
    Error {
        /// Why.
        code: ShareCode,
        /// The file's revision when `code` is [`ShareCode::StaleRevision`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current_rev: Option<u64>,
        /// Hex SHA-256 of that file, or empty when it is absent or over the cap.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current_sha: Option<String>,
    },
}

/// Why a share operation was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShareCode {
    /// A compare-and-swap revision did not match.
    StaleRevision,
    /// No such share or file.
    NotFound,
    /// The path is not a plain share-relative path.
    InvalidPath,
    /// A chunk, a file, or grep output is over its cap.
    TooLarge,
    /// The name exists and the write said `--if-absent`, the file is a
    /// link or a fifo or has more than one name, or `old` did not occur once.
    Forbidden,
    /// This idempotency key was already used for a different request.
    Conflict,
    /// `pattern` is empty or is not a regex this server can compile.
    InvalidPattern,
}
