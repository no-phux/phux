//! Share writes, removal, and the operations that still wait on a later slice.

use std::path::Path;

use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer, ShareRequest};
use serde_json::{Value, json};

use super::client::{self, share_name, share_path};
use super::read::read_slice;
use crate::tools::{ToolError, required_str, socket_arg, strict_object};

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

pub(super) async fn write(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, WRITE_ARGS, &["name", "path", "text"])?;
    let name = share_name(args)?;
    let path = share_path(args)?;
    let mode = write_mode(args)?;
    let text = client::text_bytes(args)?;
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

pub(super) async fn edit(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, EDIT_ARGS, &["name", "path", "base_rev", "old", "new"])?;
    let name = share_name(args)?;
    let path = share_path(args)?;
    let base_rev = client::required_u64(args, "base_rev")?;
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

pub(super) async fn grep(args: &Value) -> Result<Value, ToolError> {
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
    client::ensure_enabled(&socket, name).await?;
    Err(client::not_yet("S05", "share grep"))
}

pub(super) async fn changes(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, CHANGES_ARGS, &["name"])?;
    let name = share_name(args)?;
    let _since = client::optional_u64(args, "since_seq")?;
    let socket = socket_arg(args)?;
    // TODO(S06): share change feed. Do not answer with an empty change list.
    client::ensure_enabled(&socket, name).await?;
    Err(client::not_yet("S06", "share changes"))
}

pub(super) async fn rm(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, RM_ARGS, &["name", "path"])?;
    let name = share_name(args)?;
    let path = share_path(args)?;
    let socket = socket_arg(args)?;
    let answer = client::exchange(
        &socket,
        name,
        ShareRequest::Rm {
            path: path.to_owned(),
            base_rev: None,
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
    let base = client::optional_u64(args, "base_rev")?;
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

async fn write_if_absent(
    socket: &Path,
    name: &str,
    path: &str,
    bytes: &[u8],
    args: &Value,
) -> Result<Value, ToolError> {
    let key = client::optional_string(args, "idempotency_key")?;
    let upload_id =
        (bytes.len() > MAX_SHARE_DATA).then(|| uuid::Uuid::new_v4().simple().to_string());
    let mut offset = 0u64;
    loop {
        let start = usize::try_from(offset).map_err(|_| client::too_large())?;
        let end = (start + MAX_SHARE_DATA).min(bytes.len());
        let data = bytes
            .get(start..end)
            .map(<[u8]>::to_vec)
            .unwrap_or_default();
        let finished = end == bytes.len();
        let answer = client::exchange(
            socket,
            name,
            ShareRequest::Write {
                path: path.to_owned(),
                if_absent: offset == 0,
                idempotency_key: key.clone(),
                upload_id: upload_id.clone(),
                base_rev: None,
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
        Ok(rev) if rev != base_rev => client::stale_revision(rev),
        Ok(_) => client::not_yet(slice, what),
        Err(error) => error,
    }
}

async fn read_rev(socket: &Path, name: &str, path: &str) -> Result<u64, ToolError> {
    match read_slice(socket, name, path, 0, 1).await? {
        ShareAnswer::Read { rev, .. } => Ok(rev),
        _ => Err(ToolError::new("share read returned an unexpected answer")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
