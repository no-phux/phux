//! The documents the share tools return. Each type's JSON Schema is that
//! tool's published output schema, so the two cannot drift. `phux share
//! --json` prints the server's answers as they arrive instead.

use phux_client::agent::document::V1;
use phux_protocol::share::{GrepHit, ShareChangeOp, ShareEntry};
use schemars::JsonSchema;
use serde::Serialize;

/// `phux_share_ls`: one directory of a share.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct LsDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The share.
    pub name: &'a str,
    /// The directory listed, share-relative.
    pub prefix: String,
    /// False until a scan has finished one complete pass.
    pub baselined: bool,
    /// The directory's entries.
    pub entries: Vec<ShareEntry>,
}

/// `phux_share_changes`: the change feed after a sequence.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct ChangesDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The share.
    pub name: &'a str,
    /// Pass it as the next call's `since_seq`.
    pub seq: u64,
    /// Each change, oldest first.
    pub changes: Vec<Change<'a>>,
}

/// One row of the change feed.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Change<'a> {
    /// Share-relative path.
    pub path: &'a str,
    /// File revision after the change. Zero when a removal had none.
    pub rev: u64,
    /// What happened.
    pub op: ShareChangeOp,
}

/// `phux_share_grep`: the lines a pattern matched.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct GrepDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The share.
    pub name: &'a str,
    /// Each matching line.
    pub matches: Vec<GrepHit>,
    /// Whether a match cap or the output cap stopped the walk.
    pub truncated: bool,
}

/// `phux_share_read`: one page of a file, by bytes or by lines.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct ReadDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The share.
    pub name: &'a str,
    /// Share-relative path.
    pub path: &'a str,
    /// The file's revision.
    pub rev: u64,
    /// Hex SHA-256 of the whole file.
    pub sha256: String,
    /// Whole-file size.
    pub size: u64,
    /// Whether the file goes on past this page.
    pub truncated: bool,
    /// The page's first byte, for a byte page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
    /// A UTF-8 byte page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Any other byte page, base64.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_base64: Option<String>,
    /// The next page's `offset`, when truncated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<u64>,
    /// The page's first line, 1-based, for a line page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    /// The most lines asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<u32>,
    /// A line page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<String>>,
    /// The next page's `line`, when truncated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_line: Option<u64>,
}

/// `phux_share_write`: a published or staged write.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct WriteDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The share.
    pub name: &'a str,
    /// Share-relative path.
    pub path: &'a str,
    /// Published revision. Zero while staged.
    pub rev: u64,
    /// Hex SHA-256 once published. Empty while staged.
    pub sha256: String,
    /// Bytes staged or published.
    pub size: u64,
    /// The share's sequence. Unchanged while staged.
    pub seq: u64,
    /// True when the bytes are not the file yet.
    pub staged: bool,
}

/// `phux_share_edit`: one replacement, published.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct EditDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The share.
    pub name: &'a str,
    /// Share-relative path.
    pub path: String,
    /// The revision the edit was made against.
    pub base_rev: u64,
    /// The file's new revision.
    pub rev: u64,
    /// Hex SHA-256 of the edited file.
    pub sha256: String,
    /// The edited file's size.
    pub size: u64,
}

/// `phux_share_rm`: a removal.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct RmDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The share.
    pub name: &'a str,
    /// Share-relative path.
    pub path: String,
    /// The share's sequence after the removal.
    pub seq: u64,
}
