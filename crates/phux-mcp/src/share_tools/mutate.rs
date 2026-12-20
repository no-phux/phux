//! Share writes and removal.

use std::path::Path;

use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer, ShareRequest};
use serde_json::{Value, json};

use super::client::{self, share_name};
use super::document::{EditDocument, RmDocument, WriteDocument};
use super::schema::{EditRequest, RmRequest, WriteRequest};
use crate::cli_tools::typed_args;
use crate::tools::{ToolError, socket_field};
use phux_client::agent::document::V1;

pub(super) async fn write(args: &Value) -> Result<Value, ToolError> {
    let request = typed_args::<WriteRequest>(args)?;
    let name = share_name(&request.name)?;
    let mode = write_mode(&request)?;
    let socket = socket_field(request.socket.as_deref())?;
    let path = &request.path;
    let key = request.idempotency_key.clone();
    upload(&socket, name, path, request.text.as_bytes(), mode, key).await
}

pub(super) async fn edit(args: &Value) -> Result<Value, ToolError> {
    let request = typed_args::<EditRequest>(args)?;
    let name = share_name(&request.name)?;
    let socket = socket_field(request.socket.as_deref())?;
    let base_rev = request.base_rev;
    let edit = ShareRequest::Edit {
        path: request.path,
        old: request.old.into_bytes(),
        new: request.new.into_bytes(),
        base_rev: Some(base_rev),
    };
    let answer = client::exchange(&socket, name, edit).await?;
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
    Ok(json!(EditDocument {
        schema_version: V1,
        name,
        path,
        base_rev,
        rev,
        sha256,
        size,
    }))
}

pub(super) async fn rm(args: &Value) -> Result<Value, ToolError> {
    let request = typed_args::<RmRequest>(args)?;
    let name = share_name(&request.name)?;
    let socket = socket_field(request.socket.as_deref())?;
    let answer = client::exchange(
        &socket,
        name,
        ShareRequest::Rm {
            path: request.path,
            base_rev: None,
        },
    )
    .await?;
    let ShareAnswer::Removed { path, seq } = answer else {
        return Err(ToolError::new("share rm returned an unexpected answer"));
    };
    Ok(json!(RmDocument {
        schema_version: V1,
        name,
        path,
        seq,
    }))
}

enum WriteMode {
    IfAbsent,
    Base(u64),
}

/// The schema's `anyOf` says this too, but `strict` does not check it.
fn write_mode(request: &WriteRequest) -> Result<WriteMode, ToolError> {
    match (request.base_rev, request.if_absent) {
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
            return Ok(json!(WriteDocument {
                schema_version: V1,
                name,
                path,
                rev,
                sha256,
                size,
                seq,
                staged,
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
        let mode = |mut args: Value| {
            args["name"] = json!("notes");
            args["path"] = json!("a.md");
            args["text"] = json!("");
            write_mode(&typed_args::<WriteRequest>(&args)?)
        };
        assert!(matches!(
            mode(json!({"base_rev": 3})).unwrap(),
            WriteMode::Base(3)
        ));
        assert!(matches!(
            mode(json!({"if_absent": true})).unwrap(),
            WriteMode::IfAbsent
        ));
        assert!(mode(json!({})).is_err());
        assert!(mode(json!({"base_rev": 1, "if_absent": true})).is_err());
        assert!(mode(json!({"if_absent": false})).is_err());
    }

    /// Bounds the old hand parsers left to the server, refused by name
    /// before any dial.
    #[tokio::test]
    async fn arguments_outside_the_schema_are_refused_by_name() {
        let long = "a".repeat(4097);
        let huge = "a".repeat(8 * 1024 * 1024 + 1);
        for (tool, args, named) in [
            (
                "phux_share_read",
                json!({"name": "n", "path": long}),
                "`path`",
            ),
            (
                "phux_share_ls",
                json!({"name": "n", "prefix": long}),
                "`prefix`",
            ),
            (
                "phux_share_grep",
                json!({"name": "n", "pattern": long}),
                "`pattern`",
            ),
            (
                "phux_share_rm",
                json!({"name": "n", "path": "a", "socket": ""}),
                "`socket`",
            ),
            (
                "phux_share_write",
                json!({"name": "n", "path": "a", "text": huge, "if_absent": true}),
                "`text`",
            ),
            (
                "phux_share_edit",
                json!({"name": "n", "path": "a", "base_rev": 1, "old": huge, "new": ""}),
                "`old`",
            ),
        ] {
            let error = super::super::call(tool, &args).await.err().map(|e| e.0);
            assert!(
                error
                    .as_ref()
                    .is_some_and(|message| message.starts_with(named)),
                "{tool}: {error:?}"
            );
        }
    }
}
