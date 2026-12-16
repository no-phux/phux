//! Share writes, removal, and the operations that still wait on a later slice.

use std::path::Path;

use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer, ShareRequest};
use serde_json::{Value, json};

use super::client::{self, share_name, share_path};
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
const CHANGES_ARGS: &[&str] = &["name", "since_seq", "socket"];
const RM_ARGS: &[&str] = &["name", "path", "idempotency_key", "socket"];

pub(super) async fn write(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, WRITE_ARGS, &["name", "path", "text"])?;
    let name = share_name(args)?;
    let path = share_path(args)?;
    let mode = write_mode(args)?;
    let text = client::text_bytes(args)?;
    let socket = socket_arg(args)?;
    let key = client::optional_string(args, "idempotency_key")?;
    upload(&socket, name, path, &text, mode, key).await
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
    let new = required_str(args, "new")?;
    let socket = socket_arg(args)?;
    let request = ShareRequest::Edit {
        path: path.to_owned(),
        old: old.as_bytes().to_vec(),
        new: new.as_bytes().to_vec(),
        base_rev: Some(base_rev),
    };
    let answer = client::exchange(&socket, name, request).await?;
    let ShareAnswer::Edited {
        path,
        rev,
        sha256,
        size,
        ..
    } = answer
    else {
        return Err(ToolError::new("share edit returned an unexpected answer"));
    };
    Ok(json!({
        "schema_version": 1,
        "name": name,
        "path": path,
        "base_rev": base_rev,
        "rev": rev,
        "sha256": sha256,
        "size": size,
    }))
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

async fn upload(
    socket: &Path,
    name: &str,
    path: &str,
    bytes: &[u8],
    mode: WriteMode,
    key: Option<String>,
) -> Result<Value, ToolError> {
    let base_rev = match mode {
        WriteMode::IfAbsent => None,
        WriteMode::Base(rev) => Some(rev),
    };
    let upload_id =
        (bytes.len() > MAX_SHARE_DATA).then(|| uuid::Uuid::new_v4().simple().to_string());
    let mut offset = 0u64;
    loop {
        let start = usize::try_from(offset).map_err(|_| client::too_large())?;
        let end = (start + MAX_SHARE_DATA).min(bytes.len());
        let data = bytes.get(start..end).map_or_default(<[u8]>::to_vec);
        let finished = end == bytes.len();
        let answer = client::exchange(
            socket,
            name,
            ShareRequest::Write {
                path: path.to_owned(),
                if_absent: base_rev.is_none() && offset == 0,
                idempotency_key: key.clone().filter(|_| finished),
                upload_id: upload_id.clone(),
                base_rev: base_rev.filter(|_| finished),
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
