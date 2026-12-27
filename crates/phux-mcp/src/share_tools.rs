//! The tools of `phux share`, and the process that serves nothing else.
//!
//! An agent in a sandbox gets a `phux mcp` that was started with
//! `PHUX_SHARE_KEY`. It has these tools, but for the feed of changes, and never
//! those of the owner. The variable limits the tools and not the shares: only a
//! grant on `resource:KEY` does that.

use std::ffi::OsStr;

use serde_json::{Value, json};

use crate::cli_inputs::schema;
use crate::tools::{ToolError, ToolSpec, contract_error};

const KEY: &str = "PHUX_SHARE_KEY";

pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::verb("phux_share_ls", ls),
    ToolSpec::verb("phux_share_read", read),
    ToolSpec::verb("phux_share_write", write),
    ToolSpec::verb("phux_share_edit", edit),
    ToolSpec::verb("phux_share_grep", grep),
    ToolSpec::verb("phux_share_changes", changes),
    ToolSpec::verb("phux_share_rm", rm),
];

pub(crate) fn is_for_a_share() -> bool {
    std::env::var_os(KEY).is_some()
}

/// Why nothing is served with this key. One that is no text or empty was to
/// limit the tools, so they are not all served then.
pub(crate) fn refuses(key: Option<&OsStr>) -> Option<&'static str> {
    let text = key?.to_str().unwrap_or_default();
    let is_empty = text.trim().is_empty();
    is_empty.then_some("PHUX_SHARE_KEY is empty or no text; refusing to start")
}

/// [`refuses`] for the key of this process.
pub(crate) fn refusal() -> Option<&'static str> {
    refuses(std::env::var_os(KEY).as_deref())
}

fn is_served(tool: &str) -> bool {
    let is_ours = SPECS.iter().any(|spec| spec.name == tool);
    tool == "phux_operation_status" || (is_ours && tool != "phux_share_changes")
}

/// What of `catalog` this process serves.
pub(crate) fn served(mut catalog: Value) -> Value {
    if is_for_a_share()
        && let Some(tools) = catalog.as_array_mut()
    {
        tools.retain(|tool| tool["name"].as_str().is_some_and(is_served));
    }
    catalog
}

/// Refuse another tool, and another server than that of this process.
pub(crate) fn check(tool: &str, args: &Value) -> Result<(), ToolError> {
    if !is_for_a_share() {
        return Ok(());
    }
    if !is_served(tool) {
        return Err(contract_error(
            "share_key_only",
            format!("a share key cannot call {tool}"),
            "call another phux_share_* tool, or start `phux mcp` without PHUX_SHARE_KEY",
            1,
        ));
    }
    if args.get("socket").is_some() {
        return Err(ToolError::new(
            "a share key cannot set `socket`; share calls use this process's owner socket",
        ));
    }
    Ok(())
}

fn ls() -> Value {
    schema(
        "phux_share_ls",
        "List one folder of a share, or its top without prefix.",
        &["name", "prefix", "socket"],
        &json!({}),
    )
}

fn read() -> Value {
    schema(
        "phux_share_read",
        "Read one file of a share, or a part by offset and max_bytes or by line and max_lines, \
         not both. Gives text, or data_base64 when it is none, and the version of the file. \
         truncated and next_offset or next_line say that there is more.",
        &[
            "name",
            "path",
            "offset",
            "max_bytes",
            "line",
            "max_lines",
            "socket",
        ],
        &json!({ "max_bytes": { "maximum": 65536, "minimum": 1 } }),
    )
}

fn write() -> Value {
    let mut tool = schema(
        "phux_share_write",
        "Write text into one file of a share. Give if_absent for a new file, or base with the \
         version that you read: when somebody changed the file since, nothing is written and the \
         refusal has cause_code version_differs.",
        &[
            "name",
            "path",
            "if_absent",
            "base",
            "idempotency_key",
            "socket",
        ],
        &json!({}),
    );
    let input = &mut tool["inputSchema"];
    input["properties"]["text"] = json!({ "type": "string", "description": "What to write." });
    if let Some(required) = input["required"].as_array_mut() {
        required.push(json!("text"));
    }
    input["anyOf"] = json!([
        { "required": ["base"] },
        { "required": ["if_absent"], "properties": { "if_absent": { "const": true } } }
    ]);
    tool
}

fn edit() -> Value {
    schema(
        "phux_share_edit",
        "Replace old with new in one file of a share. old has to be there exactly once. With \
         base, nothing is done when the file is another version.",
        &["name", "path", "old", "new", "base", "socket"],
        &json!({}),
    )
}

fn grep() -> Value {
    schema(
        "phux_share_grep",
        "Search a share for a regex, or one file or folder of it. more says that not everything \
         was searched.",
        &["name", "pattern", "path", "fixed", "context", "socket"],
        &json!({}),
    )
}

fn changes() -> Value {
    schema(
        "phux_share_changes",
        "Say what changed in a share after since_seq, also by other programs. Give next of the \
         answer as since_seq the next time. missed says that older changes are gone: read the \
         files again.",
        &["name", "since_seq", "socket"],
        &json!({}),
    )
}

fn rm() -> Value {
    schema(
        "phux_share_rm",
        "Move one file of a share to its trash, where it is for 7 days. phux share restore puts \
         it back.",
        &["name", "path", "base", "socket"],
        &json!({}),
    )
}

/// What each tool answers: the document of its verb with `--json`.
pub(crate) fn output_schemas() -> impl Iterator<Item = (String, Value)> {
    let (text, count, yes) = (
        json!({ "type": "string" }),
        json!({ "type": "integer", "minimum": 0 }),
        json!({ "type": "boolean" }),
    );
    let list = |of: Value| json!({ "type": "array", "items": of });
    let version = json!({
        "type": "object",
        "required": ["version", "size"],
        "properties": { "version": text, "size": count },
    });
    let entry = json!({
        "type": "object",
        "required": ["name", "kind", "size"],
        "properties": {
            "name": text, "kind": { "enum": ["file", "folder", "link"] }, "size": count,
        },
    });
    let hit = json!({
        "type": "object",
        "required": ["path", "line", "text"],
        "properties": { "path": text, "line": count, "text": text },
    });
    let change = json!({
        "type": "object",
        "required": ["number", "path", "what", "now", "by", "at"],
        "properties": {
            "number": count,
            "path": text,
            "what": { "enum": ["created", "written", "removed"] },
            "now": { "anyOf": [version, { "type": "null" }] },
            "by": { "type": ["string", "null"] },
            "at": count,
        },
    });
    let file = json!({ "path": text, "version": text, "size": count });
    let mut part = file.clone();
    for (key, is) in [("text", &text), ("data_base64", &text), ("truncated", &yes)] {
        part[key] = is.clone();
    }
    for key in ["offset", "next_offset", "line", "next_line"] {
        part[key] = count.clone();
    }
    let news = json!({ "changes": list(change), "next": count, "missed": yes });
    let listing = json!({ "path": text, "entries": list(entry), "more": yes });
    let hits = json!({ "hits": list(hit), "more": yes });
    let of_file = &["path", "version", "size"][..];
    let answers = [
        ("phux_share_ls", &["path", "entries", "more"][..], listing),
        (
            "phux_share_read",
            &["path", "version", "size", "truncated"],
            part,
        ),
        ("phux_share_write", of_file, file.clone()),
        ("phux_share_edit", of_file, file),
        ("phux_share_grep", &["hits", "more"], hits),
        ("phux_share_changes", &["changes", "next", "missed"], news),
        ("phux_share_rm", &["path"], json!({ "path": text })),
    ];
    answers.into_iter().map(|(name, needed, mut properties)| {
        properties["schema_version"] = json!({ "const": 1 });
        let needed: Vec<_> = needed.iter().chain(&["schema_version"]).collect();
        let answer = json!({ "type": "object", "required": needed, "properties": properties });
        (name.to_owned(), answer)
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStrExt as _;

    use super::*;

    #[test]
    fn a_key_that_says_nothing_serves_nothing() {
        for key in ["", " \t\n"] {
            assert!(refuses(Some(OsStr::new(key))).is_some(), "{key:?}");
        }
        assert!(refuses(Some(OsStr::from_bytes(b"\xff"))).is_some());
        assert_eq!(refuses(Some(OsStr::new("agent"))), None);
        assert_eq!(refuses(None), None);
    }

    #[test]
    fn a_share_has_no_tool_of_the_owner() {
        let served: Vec<_> = crate::tools::registry()
            .map(|spec| spec.name)
            .filter(|name| is_served(name))
            .collect();
        for name in &served {
            let is_share = name.starts_with("phux_share_");
            assert!(is_share || *name == "phux_operation_status", "{name}");
        }
        assert_eq!(
            served
                .iter()
                .filter(|name| **name != "phux_operation_status")
                .count(),
            6
        );
    }
}
