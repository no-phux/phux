//! Share listing, change feed, regex search, and byte and line paging.

use std::path::Path;

use base64::Engine as _;
use phux_protocol::share::{MAX_SHARE_DATA, MAX_SHARE_FILE, ShareAnswer, ShareRequest};
use serde_json::{Value, json};

use super::client::{self, share_name, share_path};
use super::document::{Change, ChangesDocument, GrepDocument, LsDocument, ReadDocument};
use crate::tools::{ToolError, contract_error, required_str, socket_arg, strict_object};
use phux_client::agent::document::V1;

const LS_ARGS: &[&str] = &["name", "prefix", "socket"];
const CHANGES_ARGS: &[&str] = &["name", "since_seq", "socket"];
const GREP_ARGS: &[&str] = &["name", "pattern", "path", "socket"];
const READ_ARGS: &[&str] = &[
    "name",
    "path",
    "offset",
    "max_bytes",
    "line",
    "max_lines",
    "socket",
];

pub(super) async fn ls(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, LS_ARGS, &["name"])?;
    let name = share_name(args)?;
    let prefix = match args.get("prefix") {
        None => String::new(),
        Some(Value::String(prefix)) => prefix.clone(),
        Some(_) => return Err(ToolError::new("`prefix` must be a string")),
    };
    let socket = socket_arg(args)?;
    let answer = client::exchange(&socket, name, ShareRequest::Ls { prefix }).await?;
    let ShareAnswer::Ls {
        prefix,
        entries,
        baselined,
    } = answer
    else {
        return Err(ToolError::new("share ls returned an unexpected answer"));
    };
    Ok(json!(LsDocument {
        schema_version: V1,
        name,
        prefix,
        baselined,
        entries,
    }))
}

pub(super) async fn changes(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, CHANGES_ARGS, &["name"])?;
    let name = share_name(args)?;
    let after = client::optional_u64(args, "since_seq")?.unwrap_or_default();
    let socket = socket_arg(args)?;
    // The owner socket would expose the history of paths outside the grant.
    if super::share_key_set() {
        return Err(client::not_yet("S07", "share changes with a share key"));
    }
    let request = ShareRequest::Changes {
        after,
        wait_secs: 0,
        limit: phux_protocol::share::DEFAULT_SHARE_CHANGES,
    };
    match client::exchange(&socket, name, request).await? {
        ShareAnswer::Changes { changes, cursor } => Ok(json!(ChangesDocument {
            schema_version: V1,
            name,
            seq: cursor,
            changes: changes
                .iter()
                .map(|row| Change {
                    path: &row.path,
                    rev: row.rev,
                    op: row.op,
                })
                .collect(),
        })),
        ShareAnswer::CursorExpired { oldest } => Err(client::cursor_expired(oldest)),
        _ => Err(ToolError::new(
            "share changes returned an unexpected answer",
        )),
    }
}

pub(super) async fn grep(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, GREP_ARGS, &["name", "pattern"])?;
    let name = share_name(args)?;
    let pattern = required_str(args, "pattern")?;
    if pattern.is_empty() {
        return Err(ToolError::new("`pattern` must not be empty"));
    }
    let prefix = match args.get("path") {
        Some(_) => share_path(args)?.to_owned(),
        None => String::new(),
    };
    let request = ShareRequest::Grep {
        prefix,
        pattern: pattern.to_owned(),
        fixed: false,
        context: 0,
        max_matches: 0,
        all: false,
    };
    let socket = socket_arg(args)?;
    let answer = client::exchange(&socket, name, request).await?;
    let ShareAnswer::Grep { matches, truncated } = answer else {
        return Err(ToolError::new("share grep returned an unexpected answer"));
    };
    Ok(json!(GrepDocument {
        schema_version: V1,
        name,
        matches,
        truncated,
    }))
}

pub(super) async fn read(args: &Value) -> Result<Value, ToolError> {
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

enum Page {
    Bytes { offset: u64, max_bytes: u32 },
    Lines { line: u64, max_lines: u32 },
}

fn page_request(args: &Value) -> Result<Page, ToolError> {
    let offset = client::optional_u64(args, "offset")?;
    let max_bytes = client::optional_u32(args, "max_bytes")?;
    let line = client::optional_u64(args, "line")?;
    let max_lines = client::optional_u32(args, "max_lines")?;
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
    let (text, data_base64) = match String::from_utf8(data) {
        Ok(text) => (Some(text), None),
        Err(err) => (
            None,
            Some(base64::engine::general_purpose::STANDARD.encode(err.as_bytes())),
        ),
    };
    Ok(json!(ReadDocument {
        offset: Some(offset),
        truncated: next < size,
        next_offset: (next < size).then_some(next),
        text,
        data_base64,
        ..read_meta(name, path, rev, sha256, size)
    }))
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
    Ok(json!(ReadDocument {
        line: Some(line),
        max_lines: Some(max_lines),
        lines: Some(selected.lines),
        truncated: selected.truncated,
        next_line: selected.next_line,
        ..read_meta(name, path, loaded.rev, loaded.sha256, loaded.size)
    }))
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
            return Err(client::stale_revision(chunk_rev));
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

/// A page's file facts, with no page yet.
const fn read_meta<'a>(
    name: &'a str,
    path: &'a str,
    rev: u64,
    sha256: String,
    size: u64,
) -> ReadDocument<'a> {
    ReadDocument {
        schema_version: V1,
        name,
        path,
        rev,
        sha256,
        size,
        truncated: false,
        offset: None,
        text: None,
        data_base64: None,
        next_offset: None,
        line: None,
        max_lines: None,
        lines: None,
        next_line: None,
    }
}

async fn read_slice(
    socket: &Path,
    name: &str,
    path: &str,
    offset: u64,
    max: u32,
) -> Result<ShareAnswer, ToolError> {
    client::exchange(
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
