//! A share key on `phux-share/1`.
//!
//! The uplink certificate is the credential. This path does not open the
//! owner socket and does not send `Command::Share`.

use phux_protocol::share::ShareScope;
use serde_json::Value;

use super::json_err::{CliError, codes};
use super::workload::Report;

pub(super) fn send(scope: &ShareScope, push: bool) -> Result<Report, CliError> {
    let line = serde_json::json!({
        "op": if push { "write" } else { "read" },
        "share": scope.share.as_str(),
        "path": scope.prefix.as_str(),
    })
    .to_string();
    let reply = phux_client::share_link::exchange_configured(&line).map_err(|message| {
        CliError::new(
            codes::USAGE_ERROR,
            message,
            "a share key dials phux-share/1 with its certificate; it is not sent on the owner socket",
        )
    })?;
    let error = share_reply_error(&reply)
        .map_err(|message| CliError::new(codes::USAGE_ERROR, message, "nothing was written"))?;
    Err(CliError::new(
        codes::USAGE_ERROR,
        error,
        format!("{scope} was sent on phux-share/1 and nothing was written"),
    ))
}

/// The hub's error, or a refusal to treat `ok: true` as a finished copy.
pub(super) fn share_reply_error(reply: &str) -> Result<String, String> {
    let value: Value =
        serde_json::from_str(reply.trim()).map_err(|_| "the hub reply is not JSON".to_owned())?;
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        return Err(
            "refusing a share success that carries no file body; the store is not in this build"
                .to_owned(),
        );
    }
    value
        .get("error")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "the hub reply has no error".to_owned())
}

#[cfg(test)]
mod tests {
    use super::share_reply_error;

    #[test]
    fn a_forbidden_reply_is_not_a_local_write() {
        assert_eq!(
            share_reply_error(r#"{"ok":false,"error":"forbidden"}"#).expect("an error"),
            "forbidden"
        );
        assert!(share_reply_error(r#"{"ok":true,"op":"read"}"#).is_err());
    }
}
