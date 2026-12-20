//! The share tools' arguments. Each request struct's JSON Schema is that
//! tool's `inputSchema`, and the tool deserializes its arguments into it.

use phux_protocol::share::{MAX_SHARE_DATA, MAX_SHARE_FILE};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cli_tools::typed_schema;

/// `phux_share_ls`: one directory of a share.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct LsRequest {
    /// Share name from `[[share.entries]]`.
    #[schemars(length(min = 1, max = 64))]
    pub name: String,
    /// Directory inside the share. Empty lists the top.
    #[serde(default)]
    #[schemars(length(max = 4096))]
    pub prefix: String,
    /// Override the server socket. Defaults to `PHUX_SOCKET` or the daemon socket.
    pub socket: Option<String>,
}

/// `phux_share_read`: one page of a file, by bytes or by lines.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadRequest {
    /// Share name from `[[share.entries]]`.
    #[schemars(length(min = 1, max = 64))]
    pub name: String,
    /// Path inside the share. Relative, no .. and no leading slash.
    pub path: String,
    /// First byte. Byte paging.
    pub offset: Option<u64>,
    /// Most bytes to return. Default 65536.
    #[schemars(range(min = 1, max = MAX_SHARE_DATA))]
    pub max_bytes: Option<u32>,
    /// First line, 1-based. Line paging.
    #[schemars(range(min = 1))]
    pub line: Option<u64>,
    /// Most lines to return. Default 200.
    #[schemars(range(min = 1))]
    pub max_lines: Option<u32>,
    /// Override the server socket. Defaults to `PHUX_SOCKET` or the daemon socket.
    pub socket: Option<String>,
}

/// `phux_share_write`: replace or create one file.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct WriteRequest {
    /// Share name from `[[share.entries]]`.
    #[schemars(length(min = 1, max = 64))]
    pub name: String,
    /// Path inside the share. Relative, no .. and no leading slash.
    pub path: String,
    /// UTF-8 bytes to store.
    #[schemars(length(max = MAX_SHARE_FILE))]
    pub text: String,
    /// Revision the caller read. Refuses when the file's rev differs.
    pub base_rev: Option<u64>,
    /// Create the file only when it does not exist.
    #[serde(default)]
    pub if_absent: bool,
    /// Make the write safe to retry: a repeat with the same key and request
    /// answers the first write, and a different request with it returns
    /// `conflict`.
    #[schemars(length(min = 32, max = 32), pattern(r"^[0-9a-fA-F]{32}$"))]
    pub idempotency_key: Option<String>,
    /// Override the server socket. Defaults to `PHUX_SOCKET` or the daemon socket.
    pub socket: Option<String>,
}

/// `phux_share_edit`: replace one occurrence in a file.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct EditRequest {
    /// Share name from `[[share.entries]]`.
    #[schemars(length(min = 1, max = 64))]
    pub name: String,
    /// Path inside the share. Relative, no .. and no leading slash.
    pub path: String,
    /// Revision the caller read. Refuses when the file's rev differs.
    pub base_rev: u64,
    /// Exact text to replace.
    #[schemars(length(min = 1, max = MAX_SHARE_FILE))]
    pub old: String,
    /// Replacement text. Empty deletes old.
    #[schemars(length(max = MAX_SHARE_FILE))]
    pub new: String,
    /// Override the server socket. Defaults to `PHUX_SOCKET` or the daemon socket.
    pub socket: Option<String>,
}

/// `phux_share_grep`: a regex search of a share.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct GrepRequest {
    /// Share name from `[[share.entries]]`.
    #[schemars(length(min = 1, max = 64))]
    pub name: String,
    /// Regex to search for.
    pub pattern: String,
    /// Path inside the share. Relative, no .. and no leading slash.
    pub path: Option<String>,
    /// Override the server socket. Defaults to `PHUX_SOCKET` or the daemon socket.
    pub socket: Option<String>,
}

/// `phux_share_changes`: one page of the change feed.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ChangesRequest {
    /// Share name from `[[share.entries]]`.
    #[schemars(length(min = 1, max = 64))]
    pub name: String,
    /// Return changes after this share sequence. Defaults to zero.
    #[serde(default)]
    pub since_seq: u64,
    /// Override the server socket. Defaults to `PHUX_SOCKET` or the daemon socket.
    pub socket: Option<String>,
}

/// `phux_share_rm`: remove one file.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RmRequest {
    /// Share name from `[[share.entries]]`.
    #[schemars(length(min = 1, max = 64))]
    pub name: String,
    /// Path inside the share. Relative, no .. and no leading slash.
    pub path: String,
    /// Override the server socket. Defaults to `PHUX_SOCKET` or the daemon socket.
    pub socket: Option<String>,
}

pub(super) fn ls_schema() -> Value {
    typed_schema::<LsRequest>(
        "phux_share_ls",
        "List one directory of a named share. prefix empty lists the share root. \
         Returns each name with directory, size, and rev. While [share] enabled \
         is false, returns share disabled.",
    )
}

pub(super) fn read_schema() -> Value {
    typed_schema::<ReadRequest>(
        "phux_share_read",
        "Read one share file. Page by bytes with offset and max_bytes (1 to 65536), \
         or by lines with line (1-based) and max_lines. Do not pass both. \
         A byte page returns text when the slice is UTF-8, otherwise data_base64. \
         truncated and next_offset or next_line say there is more. \
         While [share] enabled is false, returns share disabled.",
    )
}

pub(super) fn write_schema() -> Value {
    let mut value = typed_schema::<WriteRequest>(
        "phux_share_write",
        "Write UTF-8 text into a share file. Requires base_rev or if_absent true, not both. \
         if_absent true creates the file and refuses when the name exists. \
         base_rev compares against the file's current revision: a mismatch returns \
         stale_revision and current_rev without changing the file. \
         While [share] enabled is false, returns share disabled.",
    );
    value["inputSchema"]["anyOf"] = json!([
        { "required": ["base_rev"], "not": { "properties": { "if_absent": { "const": true } }, "required": ["if_absent"] } },
        { "required": ["if_absent"], "properties": { "if_absent": { "const": true } }, "not": { "required": ["base_rev"] } }
    ]);
    value
}

pub(super) fn edit_schema() -> Value {
    typed_schema::<EditRequest>(
        "phux_share_edit",
        "Replace old with new in one share file at base_rev. A base_rev that is not \
         the file's current revision returns stale_revision and current_rev. \
         old must occur exactly once. While [share] enabled is false, returns share disabled.",
    )
}

pub(super) fn grep_schema() -> Value {
    typed_schema::<GrepRequest>(
        "phux_share_grep",
        "Search a share for a regex, optionally within a file or directory. \
         Returns matching lines and whether the server truncated the results. \
         While [share] enabled is false, returns share disabled.",
    )
}

pub(super) fn changes_schema() -> Value {
    typed_schema::<ChangesRequest>(
        "phux_share_changes",
        "List one page of share changes without waiting. Pass the returned seq as \
         since_seq next, even for an empty page. On cursor_expired, list the share \
         again. Unavailable with PHUX_SHARE_KEY.",
    )
}

pub(super) fn rm_schema() -> Value {
    typed_schema::<RmRequest>(
        "phux_share_rm",
        "Remove one file from a share. A directory is refused. While [share] enabled \
         is false, returns share disabled.",
    )
}
