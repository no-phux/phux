//! Input schemas for the share tools.

use phux_protocol::share::MAX_SHARE_DATA;
use serde_json::{Value, json};

#[allow(
    clippy::needless_pass_by_value,
    reason = "the properties object is embedded in the schema through the json macro"
)]
fn schema(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "properties": properties,
            "required": required,
        }
    })
}

fn name_schema() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": 64,
        "description": "Share name from [[share.entries]]."
    })
}

fn path_schema() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "description": "Path inside the share. Relative, no .. and no leading slash."
    })
}

fn socket_schema() -> Value {
    json!({ "type": "string", "description": "Override the server socket. Defaults to PHUX_SOCKET or the daemon socket." })
}

pub(super) fn ls_schema() -> Value {
    schema(
        "phux_share_ls",
        "List one directory of a named share. prefix empty lists the share root. \
         Returns each name with directory, size, and rev. While [share] enabled \
         is false, returns share disabled.",
        json!({
            "name": name_schema(),
            "prefix": { "type": "string", "description": "Directory inside the share. Empty lists the top." },
            "socket": socket_schema()
        }),
        &["name"],
    )
}

pub(super) fn read_schema() -> Value {
    schema(
        "phux_share_read",
        "Read one share file. Page by bytes with offset and max_bytes (1 to 65536), \
         or by lines with line (1-based) and max_lines. Do not pass both. \
         A byte page returns text when the slice is UTF-8, otherwise data_base64. \
         truncated and next_offset or next_line say there is more. \
         While [share] enabled is false, returns share disabled.",
        json!({
            "name": name_schema(),
            "path": path_schema(),
            "offset": { "type": "integer", "minimum": 0, "description": "First byte. Byte paging." },
            "max_bytes": { "type": "integer", "minimum": 1, "maximum": MAX_SHARE_DATA, "description": "Most bytes to return. Default 65536." },
            "line": { "type": "integer", "minimum": 1, "description": "First line, 1-based. Line paging." },
            "max_lines": { "type": "integer", "minimum": 1, "description": "Most lines to return. Default 200." },
            "socket": socket_schema()
        }),
        &["name", "path"],
    )
}

pub(super) fn write_schema() -> Value {
    let mut value = schema(
        "phux_share_write",
        "Write UTF-8 text into a share file. Requires base_rev or if_absent true, not both. \
         if_absent true creates the file and refuses when the name exists. \
         base_rev compares against the file's current revision: a mismatch returns \
         stale_revision and current_rev. A match returns not_yet_available (S05) and \
         does not write — compare-and-swap is not on this server yet. \
         While [share] enabled is false, returns share disabled.",
        json!({
            "name": name_schema(),
            "path": path_schema(),
            "text": { "type": "string", "description": "UTF-8 bytes to store." },
            "base_rev": { "type": "integer", "minimum": 0, "description": "Revision the caller read. Refuses when the file's rev differs." },
            "if_absent": { "type": "boolean", "description": "Create the file only when it does not exist." },
            "socket": socket_schema()
        }),
        &["name", "path", "text"],
    );
    value["inputSchema"]["anyOf"] = json!([
        { "required": ["base_rev"], "not": { "properties": { "if_absent": { "const": true } }, "required": ["if_absent"] } },
        { "required": ["if_absent"], "properties": { "if_absent": { "const": true } }, "not": { "required": ["base_rev"] } }
    ]);
    value
}

pub(super) fn edit_schema() -> Value {
    schema(
        "phux_share_edit",
        "Replace old with new in one share file at base_rev. A base_rev that is not \
         the file's current revision returns stale_revision and current_rev. \
         Applying the edit waits on S05: a matching base_rev returns not_yet_available \
         and does not write. While [share] enabled is false, returns share disabled.",
        json!({
            "name": name_schema(),
            "path": path_schema(),
            "base_rev": { "type": "integer", "minimum": 0 },
            "old": { "type": "string", "minLength": 1, "description": "Exact text to replace." },
            "new": { "type": "string", "description": "Replacement text. Empty deletes old." },
            "socket": socket_schema()
        }),
        &["name", "path", "base_rev", "old", "new"],
    )
}

pub(super) fn grep_schema() -> Value {
    schema(
        "phux_share_grep",
        "Search a share for pattern, optionally under path. The search waits on S05 \
         and returns not_yet_available. It does not return an empty match list. \
         While [share] enabled is false, returns share disabled.",
        json!({
            "name": name_schema(),
            "pattern": { "type": "string", "minLength": 1 },
            "path": path_schema(),
            "socket": socket_schema()
        }),
        &["name", "pattern"],
    )
}

pub(super) fn changes_schema() -> Value {
    schema(
        "phux_share_changes",
        "List share changes after since_seq. The feed waits on S06 and returns \
         not_yet_available. It does not return an empty change list. \
         While [share] enabled is false, returns share disabled.",
        json!({
            "name": name_schema(),
            "since_seq": { "type": "integer", "minimum": 0, "description": "Return changes after this share sequence. Omit for the whole feed." },
            "socket": socket_schema()
        }),
        &["name"],
    )
}

pub(super) fn rm_schema() -> Value {
    schema(
        "phux_share_rm",
        "Remove one file from a share. A directory is refused. While [share] enabled \
         is false, returns share disabled.",
        json!({
            "name": name_schema(),
            "path": path_schema(),
            "socket": socket_schema()
        }),
        &["name", "path"],
    )
}
