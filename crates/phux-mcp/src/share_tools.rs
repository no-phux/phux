//! Share tools: `phux_share_ls`, `phux_share_read`, `phux_share_write`,
//! `phux_share_edit`, `phux_share_grep`, `phux_share_changes`, and
//! `phux_share_rm`.
//!
//! Each call goes through [`phux_client::share::share`], the client `phux
//! share` uses, so a later remote transport does not change this slice.
//! A sandboxed agent is started with `PHUX_SHARE_KEY` set. That process
//! serves these tools (and the adapter ledger) only. It is not the owner
//! MCP server: a share key never receives kill, input, or the owner socket's
//! other tools (confused deputy).
//!
//! Compare-and-swap edit, grep, and the change feed are not on this branch.
//! Those tools keep their final schemas and return `not_yet_available`.
//! A `base_rev` that does not match the file's current revision is a real
//! `stale_revision` from the read. A match does not write.

use std::path::Path;

use base64::Engine as _;
use phux_client::attach::AttachError;
use phux_protocol::share::{
    MAX_SHARE_DATA, MAX_SHARE_FILE, ShareAnswer, ShareCode, ShareEntry, ShareRequest,
};
use serde_json::{Value, json};

use crate::tools::{
    ToolError, ToolFuture, ToolSpec, contract_error, required_str, socket_arg, strict_object,
    transport_error,
};

/// Share tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::by_name("phux_share_ls", ls_schema, boxed_call),
    ToolSpec::by_name("phux_share_read", read_schema, boxed_call),
    ToolSpec::by_name("phux_share_write", write_schema, boxed_call),
    ToolSpec::by_name("phux_share_edit", edit_schema, boxed_call),
    ToolSpec::by_name("phux_share_grep", grep_schema, boxed_call),
    ToolSpec::by_name("phux_share_changes", changes_schema, boxed_call),
    ToolSpec::by_name("phux_share_rm", rm_schema, boxed_call),
];

const LS_ARGS: &[&str] = &["name", "prefix", "socket"];
const READ_ARGS: &[&str] = &[
    "name",
    "path",
    "offset",
    "max_bytes",
    "line",
    "max_lines",
    "socket",
];
const WRITE_ARGS: &[&str] = &[
    "name",
    "path",
    "text",
    "base_rev",
    "if_absent",
    "idempotency_key",
    "socket",
];
const EDIT_ARGS: &[&str] = &[
    "name",
    "path",
    "base_rev",
    "old",
    "new",
    "idempotency_key",
    "socket",
];
const GREP_ARGS: &[&str] = &["name", "pattern", "path", "socket"];
const CHANGES_ARGS: &[&str] = &["name", "since_seq", "socket"];
const RM_ARGS: &[&str] = &["name", "path", "idempotency_key", "socket"];

/// Whether this process is the share deputy for a sandboxed agent.
///
/// The key is not sent on the wire. Its presence is what keeps the owner
/// tool catalog off this process. S07 authenticates the same client remotely.
pub(crate) fn share_key_set() -> bool {
    std::env::var("PHUX_SHARE_KEY").is_ok_and(|key| !key.trim().is_empty())
}

/// A share-key process may call share tools and the adapter ledger only.
pub(crate) fn admits(name: &str) -> bool {
    !share_key_set() || name.starts_with("phux_share_") || name == "phux_operation_status"
}

/// Drop owner tools from `catalog` when [`share_key_set`] is set.
pub(crate) fn served_tools(catalog: Value) -> Value {
    let Value::Array(tools) = catalog else {
        return catalog;
    };
    if !share_key_set() {
        return Value::Array(tools);
    }
    Value::Array(
        tools
            .into_iter()
            .filter(|tool| tool.get("name").and_then(Value::as_str).is_some_and(admits))
            .collect(),
    )
}

/// Refusal for an owner tool called with a share key.
pub(crate) fn owner_socket_refused(name: &str) -> ToolError {
    contract_error(
        "share_key_only",
        format!("a share key cannot call {name}; sandboxed agents do not get the owner MCP socket"),
        "call a phux_share_* tool, or run the owner MCP without PHUX_SHARE_KEY",
        1,
    )
}

fn boxed_call<'a>(name: &'static str, args: &'a Value) -> ToolFuture<'a> {
    Box::pin(call(name, args))
}

async fn call(name: &str, args: &Value) -> Result<Value, ToolError> {
    match name {
        "phux_share_ls" => ls(args).await,
        "phux_share_read" => read(args).await,
        "phux_share_write" => write(args).await,
        "phux_share_edit" => edit(args).await,
        "phux_share_grep" => grep(args).await,
        "phux_share_changes" => changes(args).await,
        "phux_share_rm" => rm(args).await,
        other => Err(ToolError::new(format!("unknown share tool: {other}"))),
    }
}

async fn ls(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, LS_ARGS, &["name"])?;
    let name = share_name(args)?;
    let prefix = match args.get("prefix") {
        None => String::new(),
        Some(Value::String(prefix)) => prefix.clone(),
        Some(_) => return Err(ToolError::new("`prefix` must be a string")),
    };
    let socket = socket_arg(args)?;
    let answer = exchange(&socket, name, ShareRequest::Ls { prefix }).await?;
    let ShareAnswer::Ls { prefix, entries } = answer else {
        return Err(ToolError::new("share ls returned an unexpected answer"));
    };
    Ok(json!({
        "schema_version": 1,
        "name": name,
        "prefix": prefix,
        "entries": entries.iter().map(entry_json).collect::<Vec<_>>(),
    }))
}

async fn read(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, READ_ARGS, &["name", "path"])?;
    let name = share_name(args)?;
    let path = share_path(args)?;
    let page = page_request(args)?;
    let socket = socket_arg(args)?;
    match page {
        Page::Bytes { offset, max_bytes } => {
            read_bytes(&socket, name, path, offset, max_bytes).await
        }
        Page::Lines { line, max_lines } => read_lines(&socket, name, path, line, max_lines).await,
    }
}

async fn write(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, WRITE_ARGS, &["name", "path", "text"])?;
    let name = share_name(args)?;
    let path = share_path(args)?;
    let mode = write_mode(args)?;
    let text = text_bytes(args)?;
    let socket = socket_arg(args)?;
    match mode {
        WriteMode::IfAbsent => write_if_absent(&socket, name, path, &text, args).await,
        WriteMode::Base(base_rev) => {
            // TODO(S05): server compare-and-swap. A mismatch is refused from
            // the read revision. A match must not write: this client cannot
            // publish atomically.
            drop(text);
            Err(cas_unavailable(
                &socket,
                name,
                path,
                base_rev,
                "S05",
                "compare-and-swap write",
            )
            .await)
        }
    }
}

async fn edit(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, EDIT_ARGS, &["name", "path", "base_rev", "old", "new"])?;
    let name = share_name(args)?;
    let path = share_path(args)?;
    let base_rev = required_u64(args, "base_rev")?;
    let old = required_str(args, "old")?;
    if old.is_empty() {
        return Err(ToolError::new("`old` must not be empty"));
    }
    let _new = required_str(args, "new")?;
    let socket = socket_arg(args)?;
    // TODO(S05): apply the replacement under compare-and-swap. Until then a
    // matching base_rev does not write.
    Err(cas_unavailable(&socket, name, path, base_rev, "S05", "share edit").await)
}

async fn grep(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, GREP_ARGS, &["name", "pattern"])?;
    let name = share_name(args)?;
    let pattern = required_str(args, "pattern")?;
    if pattern.is_empty() {
        return Err(ToolError::new("`pattern` must not be empty"));
    }
    if let Some(path) = args.get("path")
        && !path.is_string()
    {
        return Err(ToolError::new("`path` must be a string"));
    }
    let socket = socket_arg(args)?;
    // TODO(S05): share grep. Do not answer with an empty match list.
    ensure_enabled(&socket, name).await?;
    Err(not_yet("S05", "share grep"))
}

async fn changes(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, CHANGES_ARGS, &["name"])?;
    let name = share_name(args)?;
    let _since = optional_u64(args, "since_seq")?;
    let socket = socket_arg(args)?;
    // TODO(S06): share change feed. Do not answer with an empty change list.
    ensure_enabled(&socket, name).await?;
    Err(not_yet("S06", "share changes"))
}

async fn rm(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, RM_ARGS, &["name", "path"])?;
    let name = share_name(args)?;
    let path = share_path(args)?;
    let socket = socket_arg(args)?;
    let answer = exchange(
        &socket,
        name,
        ShareRequest::Rm {
            path: path.to_owned(),
        },
    )
    .await?;
    let ShareAnswer::Removed { path, seq } = answer else {
        return Err(ToolError::new("share rm returned an unexpected answer"));
    };
    Ok(json!({
        "schema_version": 1,
        "name": name,
        "path": path,
        "seq": seq,
    }))
}

enum WriteMode {
    IfAbsent,
    Base(u64),
}

fn write_mode(args: &Value) -> Result<WriteMode, ToolError> {
    let base = optional_u64(args, "base_rev")?;
    let absent = match args.get("if_absent") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err(ToolError::new("`if_absent` must be a boolean")),
    };
    match (base, absent) {
        (Some(rev), false) => Ok(WriteMode::Base(rev)),
        (None, true) => Ok(WriteMode::IfAbsent),
        _ => Err(ToolError::new(
            "write requires `base_rev` or `if_absent: true`, and not both",
        )),
    }
}

enum Page {
    Bytes { offset: u64, max_bytes: u32 },
    Lines { line: u64, max_lines: u32 },
}

fn page_request(args: &Value) -> Result<Page, ToolError> {
    let offset = optional_u64(args, "offset")?;
    let max_bytes = optional_u32(args, "max_bytes")?;
    let line = optional_u64(args, "line")?;
    let max_lines = optional_u32(args, "max_lines")?;
    let by_byte = offset.is_some() || max_bytes.is_some();
    let by_line = line.is_some() || max_lines.is_some();
    if by_byte && by_line {
        return Err(ToolError::new(
            "pass line paging (`line`, `max_lines`) or byte paging (`offset`, `max_bytes`), not both",
        ));
    }
    if by_line {
        let line = line.unwrap_or(1);
        if line == 0 {
            return Err(ToolError::new("`line` is 1-based"));
        }
        let max_lines = max_lines.unwrap_or(200);
        if max_lines == 0 {
            return Err(ToolError::new("`max_lines` must be at least 1"));
        }
        return Ok(Page::Lines { line, max_lines });
    }
    let offset = offset.unwrap_or(0);
    let max_bytes = max_bytes.unwrap_or_else(|| u32::try_from(MAX_SHARE_DATA).unwrap_or(u32::MAX));
    if max_bytes == 0 || usize::try_from(max_bytes).unwrap_or(usize::MAX) > MAX_SHARE_DATA {
        return Err(ToolError::new(format!(
            "`max_bytes` must be from 1 to {MAX_SHARE_DATA}"
        )));
    }
    Ok(Page::Bytes { offset, max_bytes })
}

async fn read_bytes(
    socket: &Path,
    name: &str,
    path: &str,
    offset: u64,
    max_bytes: u32,
) -> Result<Value, ToolError> {
    let ShareAnswer::Read {
        rev,
        sha256,
        size,
        offset,
        data,
    } = read_slice(socket, name, path, offset, max_bytes).await?
    else {
        return Err(ToolError::new("share read returned an unexpected answer"));
    };
    let next = offset.saturating_add(data.len() as u64);
    let mut document = read_meta(name, path, rev, &sha256, size);
    document["offset"] = json!(offset);
    document["truncated"] = json!(next < size);
    if next < size {
        document["next_offset"] = json!(next);
    }
    attach_bytes(&mut document, &data);
    Ok(document)
}

async fn read_lines(
    socket: &Path,
    name: &str,
    path: &str,
    line: u64,
    max_lines: u32,
) -> Result<Value, ToolError> {
    let loaded = read_all(socket, name, path).await?;
    let text = std::str::from_utf8(&loaded.data).map_err(|_| {
        contract_error(
            "binary",
            "share read is not UTF-8; page it with offset and max_bytes",
            "pass offset and max_bytes instead of line and max_lines",
            1,
        )
    })?;
    let selected = select_lines(text, line, max_lines);
    let mut document = read_meta(name, path, loaded.rev, &loaded.sha256, loaded.size);
    document["line"] = json!(line);
    document["max_lines"] = json!(max_lines);
    document["lines"] = json!(selected.lines);
    document["truncated"] = json!(selected.truncated);
    if let Some(next) = selected.next_line {
        document["next_line"] = json!(next);
    }
    Ok(document)
}

struct Loaded {
    rev: u64,
    sha256: String,
    size: u64,
    data: Vec<u8>,
}

async fn read_all(socket: &Path, name: &str, path: &str) -> Result<Loaded, ToolError> {
    let mut data = Vec::new();
    let mut offset = 0u64;
    let mut rev = 0u64;
    let mut sha256 = String::new();
    let mut size = 0u64;
    loop {
        let ShareAnswer::Read {
            rev: chunk_rev,
            sha256: chunk_sha,
            size: chunk_size,
            data: chunk,
            ..
        } = read_slice(
            socket,
            name,
            path,
            offset,
            u32::try_from(MAX_SHARE_DATA).unwrap_or(u32::MAX),
        )
        .await?
        else {
            return Err(ToolError::new("share read returned an unexpected answer"));
        };
        if offset == 0 {
            rev = chunk_rev;
            sha256 = chunk_sha;
            size = chunk_size;
        } else if chunk_rev != rev {
            return Err(stale_revision(chunk_rev));
        }
        data.extend(chunk);
        if data.len() as u64 >= size || data.len() as u64 > MAX_SHARE_FILE {
            break;
        }
        let next = data.len() as u64;
        if next == offset {
            break;
        }
        offset = next;
    }
    Ok(Loaded {
        rev,
        sha256,
        size,
        data,
    })
}

struct LinePage {
    lines: Vec<String>,
    truncated: bool,
    next_line: Option<u64>,
}

fn select_lines(text: &str, line: u64, max_lines: u32) -> LinePage {
    let all: Vec<&str> = text.lines().collect();
    let start = usize::try_from(line.saturating_sub(1)).unwrap_or(usize::MAX);
    if start >= all.len() {
        return LinePage {
            lines: Vec::new(),
            truncated: false,
            next_line: None,
        };
    }
    let count = usize::try_from(max_lines).unwrap_or(usize::MAX);
    let end = start.saturating_add(count).min(all.len());
    let truncated = end < all.len();
    LinePage {
        lines: all[start..end]
            .iter()
            .map(|line| (*line).to_owned())
            .collect(),
        truncated,
        next_line: truncated.then_some(u64::try_from(end).unwrap_or(u64::MAX).saturating_add(1)),
    }
}

fn read_meta(name: &str, path: &str, rev: u64, sha256: &str, size: u64) -> Value {
    json!({
        "schema_version": 1,
        "name": name,
        "path": path,
        "rev": rev,
        "sha256": sha256,
        "size": size,
    })
}

fn attach_bytes(document: &mut Value, data: &[u8]) {
    match std::str::from_utf8(data) {
        Ok(text) => document["text"] = json!(text),
        Err(_) => {
            document["data_base64"] = json!(base64::engine::general_purpose::STANDARD.encode(data));
        }
    }
}

async fn read_slice(
    socket: &Path,
    name: &str,
    path: &str,
    offset: u64,
    max: u32,
) -> Result<ShareAnswer, ToolError> {
    exchange(
        socket,
        name,
        ShareRequest::Read {
            path: path.to_owned(),
            offset,
            max,
        },
    )
    .await
}

async fn write_if_absent(
    socket: &Path,
    name: &str,
    path: &str,
    bytes: &[u8],
    args: &Value,
) -> Result<Value, ToolError> {
    let key = optional_string(args, "idempotency_key")?;
    let mut offset = 0u64;
    loop {
        let start = usize::try_from(offset).map_err(|_| too_large())?;
        let end = (start + MAX_SHARE_DATA).min(bytes.len());
        let data = bytes
            .get(start..end)
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        let finished = end == bytes.len();
        let answer = exchange(
            socket,
            name,
            ShareRequest::Write {
                path: path.to_owned(),
                if_absent: offset == 0,
                idempotency_key: key.clone(),
                offset,
                data,
                end: finished,
            },
        )
        .await?;
        let ShareAnswer::Write {
            rev,
            sha256,
            size,
            seq,
            staged,
        } = answer
        else {
            return Err(ToolError::new("share write returned an unexpected answer"));
        };
        if finished {
            return Ok(json!({
                "schema_version": 1,
                "name": name,
                "path": path,
                "rev": rev,
                "sha256": sha256,
                "size": size,
                "seq": seq,
                "staged": staged,
            }));
        }
        offset = end as u64;
    }
}

/// Read `path` and refuse. A mismatched `base_rev` is `stale_revision`.
/// A match is `not_yet_available` and does not write.
async fn cas_unavailable(
    socket: &Path,
    name: &str,
    path: &str,
    base_rev: u64,
    slice: &str,
    what: &str,
) -> ToolError {
    match read_rev(socket, name, path).await {
        Ok(rev) if rev != base_rev => stale_revision(rev),
        Ok(_) => not_yet(slice, what),
        Err(error) => error,
    }
}

async fn read_rev(socket: &Path, name: &str, path: &str) -> Result<u64, ToolError> {
    match read_slice(socket, name, path, 0, 1).await? {
        ShareAnswer::Read { rev, .. } => Ok(rev),
        _ => Err(ToolError::new("share read returned an unexpected answer")),
    }
}

async fn ensure_enabled(socket: &Path, name: &str) -> Result<(), ToolError> {
    match phux_client::share::share(
        socket,
        name,
        ShareRequest::Ls {
            prefix: String::new(),
        },
    )
    .await
    {
        Ok(ShareAnswer::Error { code }) => Err(from_code(code)),
        Ok(_) => Ok(()),
        Err(error) => Err(map_transport(&error, socket)),
    }
}

async fn exchange(
    socket: &Path,
    name: &str,
    request: ShareRequest,
) -> Result<ShareAnswer, ToolError> {
    match phux_client::share::share(socket, name, request).await {
        Ok(ShareAnswer::Error { code }) => Err(from_code(code)),
        Ok(answer) => Ok(answer),
        Err(error) => Err(map_transport(&error, socket)),
    }
}

fn map_transport(error: &AttachError, socket: &Path) -> ToolError {
    if let AttachError::Refused(message) = error {
        let folded = message.to_ascii_lowercase();
        if folded.contains("does not answer share") || folded.contains("share is off") {
            return share_disabled();
        }
    }
    transport_error(error, socket, "share")
}

fn share_disabled() -> ToolError {
    contract_error(
        "share_disabled",
        "share disabled",
        "set [share] enabled = true",
        1,
    )
}

fn stale_revision(current_rev: u64) -> ToolError {
    let error = contract_error(
        "stale_revision",
        format!("the revision is stale; current_rev is {current_rev}"),
        "re-read the file and retry with that rev",
        1,
    );
    enrich(&error, |document| {
        document["error"]["current_rev"] = json!(current_rev);
    })
}

fn not_yet(slice: &str, what: &str) -> ToolError {
    let error = contract_error(
        "not_yet_available",
        format!("{what} is not yet available"),
        "wait for the slice named in error.waiting_on; do not treat this as an empty success",
        1,
    );
    enrich(&error, |document| {
        document["error"]["waiting_on"] = json!(slice);
    })
}

fn from_code(code: ShareCode) -> ToolError {
    let (name, message) = match code {
        ShareCode::StaleRevision => ("stale_revision", "the revision is stale"),
        ShareCode::NotFound => ("not_found", "not found"),
        ShareCode::InvalidPath => ("invalid_path", "the path is not inside the share"),
        ShareCode::TooLarge => ("too_large", "the file is too large"),
        ShareCode::Forbidden => ("forbidden", "the write was refused"),
    };
    contract_error(name, message, "see the share tool's structured error", 1)
}

fn too_large() -> ToolError {
    from_code(ShareCode::TooLarge)
}

fn enrich(error: &ToolError, edit: impl FnOnce(&mut Value)) -> ToolError {
    let mut document = error.document();
    edit(&mut document);
    ToolError::with_document(document.to_string(), document)
}

fn entry_json(entry: &ShareEntry) -> Value {
    json!({
        "name": entry.name,
        "directory": entry.directory,
        "size": entry.size,
        "rev": entry.rev,
    })
}

fn share_name(args: &Value) -> Result<&str, ToolError> {
    let name = required_str(args, "name")?;
    if phux_config::valid_share_name(name) {
        Ok(name)
    } else {
        Err(ToolError::new(format!("{name:?} is not a share name")))
    }
}

fn share_path(args: &Value) -> Result<&str, ToolError> {
    let path = required_str(args, "path")?;
    if path.is_empty() {
        Err(ToolError::new("`path` must not be empty"))
    } else {
        Ok(path)
    }
}

fn text_bytes(args: &Value) -> Result<Vec<u8>, ToolError> {
    let text = required_str(args, "text")?;
    let bytes = text.as_bytes();
    if bytes.len() as u64 > MAX_SHARE_FILE {
        return Err(too_large());
    }
    Ok(bytes.to_vec())
}

fn optional_string(args: &Value, key: &str) -> Result<Option<String>, ToolError> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(ToolError::new(format!("`{key}` must be a string"))),
    }
}

fn optional_u64(args: &Value, key: &str) -> Result<Option<u64>, ToolError> {
    match args.get(key) {
        None => Ok(None),
        Some(value) => Ok(Some(number_u64(value, key)?)),
    }
}

fn required_u64(args: &Value, key: &str) -> Result<u64, ToolError> {
    let Some(value) = args.get(key) else {
        return Err(ToolError::new(format!("missing required integer `{key}`")));
    };
    number_u64(value, key)
}

fn optional_u32(args: &Value, key: &str) -> Result<Option<u32>, ToolError> {
    optional_u64(args, key)?
        .map(|value| {
            u32::try_from(value)
                .map_err(|_| ToolError::new(format!("`{key}` does not fit an integer")))
        })
        .transpose()
}

fn number_u64(value: &Value, key: &str) -> Result<u64, ToolError> {
    value
        .as_u64()
        .ok_or_else(|| ToolError::new(format!("`{key}` must be a non-negative integer")))
}

fn ls_schema() -> Value {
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

fn read_schema() -> Value {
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

fn write_schema() -> Value {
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

fn edit_schema() -> Value {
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

fn grep_schema() -> Value {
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

fn changes_schema() -> Value {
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

fn rm_schema() -> Value {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_paging_slices_one_based_lines() {
        let page = select_lines("alpha\nbeta\ngamma\n", 2, 1);
        assert_eq!(page.lines, ["beta"]);
        assert!(page.truncated);
        assert_eq!(page.next_line, Some(3));
        let rest = select_lines("alpha\nbeta\ngamma\n", 2, 10);
        assert_eq!(rest.lines, ["beta", "gamma"]);
        assert!(!rest.truncated);
        assert_eq!(rest.next_line, None);
    }

    #[test]
    fn write_requires_exactly_one_of_base_rev_or_if_absent() {
        assert!(matches!(
            write_mode(&json!({"base_rev": 3})).unwrap(),
            WriteMode::Base(3)
        ));
        assert!(matches!(
            write_mode(&json!({"if_absent": true})).unwrap(),
            WriteMode::IfAbsent
        ));
        assert!(write_mode(&json!({})).is_err());
        assert!(write_mode(&json!({"base_rev": 1, "if_absent": true})).is_err());
        assert!(write_mode(&json!({"if_absent": false})).is_err());
    }

    #[test]
    fn byte_and_line_paging_are_mutually_exclusive() {
        assert!(page_request(&json!({"offset": 1, "line": 1})).is_err());
        let bytes = page_request(&json!({"offset": 2, "max_bytes": 3})).unwrap();
        assert!(matches!(
            bytes,
            Page::Bytes {
                offset: 2,
                max_bytes: 3
            }
        ));
        let lines = page_request(&json!({"line": 4, "max_lines": 5})).unwrap();
        assert!(matches!(
            lines,
            Page::Lines {
                line: 4,
                max_lines: 5
            }
        ));
    }
}
