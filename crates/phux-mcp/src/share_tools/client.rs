//! The share client call and the argument checks every tool shares.

use std::path::Path;

use phux_client::attach::AttachError;
use phux_protocol::share::{MAX_SHARE_FILE, ShareAnswer, ShareCode, ShareEntry, ShareRequest};
use serde_json::{Value, json};

use crate::tools::{ToolError, contract_error, required_str, transport_error};

pub(super) async fn exchange(
    socket: &Path,
    name: &str,
    request: ShareRequest,
) -> Result<ShareAnswer, ToolError> {
    match phux_client::share::share(socket, name, request).await {
        Ok(ShareAnswer::Error {
            code,
            current_rev,
            current_sha,
            detail,
        }) => Err(from_code(code, current_rev, current_sha, detail)),
        Ok(answer) => Ok(answer),
        Err(error) => Err(map_transport(&error, socket)),
    }
}

pub(super) async fn ensure_enabled(socket: &Path, name: &str) -> Result<(), ToolError> {
    match phux_client::share::share(
        socket,
        name,
        ShareRequest::Ls {
            prefix: String::new(),
        },
    )
    .await
    {
        Ok(ShareAnswer::Error {
            code,
            current_rev,
            current_sha,
            detail,
        }) => Err(from_code(code, current_rev, current_sha, detail)),
        Ok(_) => Ok(()),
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

pub(super) fn stale_revision(current_rev: u64) -> ToolError {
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

pub(super) fn not_yet(slice: &str, what: &str) -> ToolError {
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

pub(super) fn from_code(
    code: ShareCode,
    current_rev: Option<u64>,
    current_sha: Option<String>,
    detail: Option<String>,
) -> ToolError {
    let (name, message) = match code {
        ShareCode::StaleRevision => ("stale_revision", "the revision is stale"),
        ShareCode::NotFound => ("not_found", "not found"),
        ShareCode::InvalidPath => ("invalid_path", "the path is not inside the share"),
        ShareCode::TooLarge => ("too_large", "the file is too large"),
        ShareCode::Forbidden => ("forbidden", "the write was refused"),
        ShareCode::Conflict => ("conflict", "this idempotency key was already used"),
        ShareCode::InvalidPattern => ("invalid_pattern", "the pattern is empty or not a regex"),
    };
    let error = contract_error(name, message, "see the share tool's structured error", 1);
    enrich(&error, |document| {
        if let Some(rev) = current_rev {
            document["error"]["current_rev"] = json!(rev);
        }
        if let Some(sha) = current_sha {
            document["error"]["current_sha"] = json!(sha);
        }
        if let Some(detail) = detail {
            document["error"]["detail"] = json!(detail);
        }
    })
}

pub(super) fn too_large() -> ToolError {
    from_code(ShareCode::TooLarge, None, None, None)
}

fn enrich(error: &ToolError, edit: impl FnOnce(&mut Value)) -> ToolError {
    let mut document = error.document();
    edit(&mut document);
    ToolError::with_document(document.to_string(), document)
}

pub(super) fn entry_json(entry: &ShareEntry) -> Value {
    json!({
        "name": entry.name,
        "directory": entry.directory,
        "size": entry.size,
        "rev": entry.rev,
    })
}

pub(super) fn share_name(args: &Value) -> Result<&str, ToolError> {
    let name = required_str(args, "name")?;
    if phux_config::valid_share_name(name) {
        Ok(name)
    } else {
        Err(ToolError::new(format!(
            "{} is not a share name",
            phux_protocol::text::quoted(name)
        )))
    }
}

pub(super) fn share_path(args: &Value) -> Result<&str, ToolError> {
    let path = required_str(args, "path")?;
    if path.is_empty() {
        Err(ToolError::new("`path` must not be empty"))
    } else {
        Ok(path)
    }
}

pub(super) fn text_bytes(args: &Value) -> Result<Vec<u8>, ToolError> {
    let text = required_str(args, "text")?;
    let bytes = text.as_bytes();
    if bytes.len() as u64 > MAX_SHARE_FILE {
        return Err(too_large());
    }
    Ok(bytes.to_vec())
}

pub(super) fn optional_string(args: &Value, key: &str) -> Result<Option<String>, ToolError> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(ToolError::new(format!("`{key}` must be a string"))),
    }
}

pub(super) fn optional_u64(args: &Value, key: &str) -> Result<Option<u64>, ToolError> {
    match args.get(key) {
        None => Ok(None),
        Some(value) => Ok(Some(number_u64(value, key)?)),
    }
}

pub(super) fn required_u64(args: &Value, key: &str) -> Result<u64, ToolError> {
    let Some(value) = args.get(key) else {
        return Err(ToolError::new(format!("missing required integer `{key}`")));
    };
    number_u64(value, key)
}

pub(super) fn optional_u32(args: &Value, key: &str) -> Result<Option<u32>, ToolError> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_maps_to_the_conflict_tool_error() {
        let error = from_code(ShareCode::Conflict, None, None, None);
        assert_eq!(error.document()["error"]["code"], "conflict");
        assert!(error.document()["error"].get("detail").is_none());
    }

    #[test]
    fn invalid_pattern_maps_to_the_invalid_pattern_tool_error() {
        let error = from_code(ShareCode::InvalidPattern, None, None, None);
        assert_eq!(error.document()["error"]["code"], "invalid_pattern");
    }

    #[tokio::test]
    async fn refusal_detail_survives_exchange_and_enabled_probe() {
        use phux_client::testkit::{ScriptSpec, ScriptedServer};

        for probe in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let socket = temp.path().join("s");
            let listener = tokio::net::UnixListener::bind(&socket).unwrap();
            let sha = "ab".repeat(32);
            let answer = ShareAnswer::Error {
                code: ShareCode::TooLarge,
                detail: Some("file limit is 4 bytes".to_owned()),
                current_rev: Some(7),
                current_sha: Some(sha.clone()),
            };
            let serialized = serde_json::to_string(&answer).unwrap();
            let spec = ScriptSpec::new().share_responder(move |_, _| serialized.clone());
            let server = tokio::spawn(async move { ScriptedServer::accept(&listener, spec).await });
            let error = if probe {
                ensure_enabled(&socket, "notes").await.unwrap_err()
            } else {
                exchange(
                    &socket,
                    "notes",
                    ShareRequest::Ls {
                        prefix: String::new(),
                    },
                )
                .await
                .unwrap_err()
            };
            server.await.unwrap();
            let document = error.document();
            assert_eq!(document["error"]["code"], "too_large");
            assert_eq!(document["error"]["detail"], "file limit is 4 bytes");
            assert_eq!(document["error"]["current_rev"], 7);
            assert_eq!(document["error"]["current_sha"], sha);
        }
    }
}
