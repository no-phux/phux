//! Server replies in human words, for errors that must name a refusal's
//! code or say what an unexpected reply was without dumping it as Rust
//! `Debug` text (`docs/cli-style.md#errors`).

use phux_client::kill::ShutdownOutcome;
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};

/// A wire error code as words: `permission denied`, or `code 300` for one
/// this build does not name.
pub(crate) fn code(code: ErrorCode) -> String {
    let words = match code {
        ErrorCode::VersionIncompatible => "incompatible version",
        ErrorCode::UnknownMessageType => "unknown message type",
        ErrorCode::MalformedMessage => "malformed message",
        ErrorCode::FrameTooLarge => "frame too large",
        ErrorCode::CodecUnavailable => "codec unavailable",
        ErrorCode::Unsupported => "unsupported",
        ErrorCode::NotAttached => "not attached",
        ErrorCode::AlreadyAttached => "already attached",
        ErrorCode::SessionNotFound => "session not found",
        ErrorCode::WindowNotFound => "tab not found",
        ErrorCode::TerminalNotFound => "pane not found",
        ErrorCode::ClientNotFound => "client not found",
        ErrorCode::UnsupportedSatelliteRoute => "no route to that host",
        ErrorCode::SatelliteUnreachable => "host unreachable",
        ErrorCode::InvalidCommand => "invalid command",
        ErrorCode::PermissionDenied => "permission denied",
        ErrorCode::ResourceExhausted => "out of resources",
        ErrorCode::UnsafePaste => "unsafe paste",
        ErrorCode::InputLeaseHeld => "input held by another client",
        ErrorCode::InputDeliveryUnknown => "input delivery unknown",
        ErrorCode::CanonicalLimitExceeded => "line too long",
        ErrorCode::InputNotWritten => "input not written",
        ErrorCode::WrongResourceKind => "wrong kind of pane",
        ErrorCode::NotProducer => "not the producer",
        ErrorCode::RecordInvalid => "invalid record",
        ErrorCode::Overflow => "overflow",
        ErrorCode::PreconditionFailed => "precondition failed",
        ErrorCode::IncarnationChanged => "host restarted",
        ErrorCode::NotFound => "not found",
        ErrorCode::Unavailable => "unavailable",
        ErrorCode::InternalError => "internal error",
        other => return format!("code {}", other.as_wire()),
    };
    words.to_owned()
}

/// What kind of reply `result` is, for "expected X, got Y" errors:
/// `an error (permission denied)`, `a JSON value`, `a bare OK`.
pub(crate) fn kind(result: &CommandResult) -> String {
    match result {
        CommandResult::Ok => "a bare OK".to_owned(),
        CommandResult::OkWith(value) => value_kind(value),
        CommandResult::Error { code: c, .. } => format!("an error ({})", code(*c)),
        CommandResult::Refused(refusal) => format!("a refusal ({})", refusal.as_str()),
        CommandResult::Accepted { .. } => "an accepted operation".to_owned(),
        _ => "a reply this build does not know".to_owned(),
    }
}

/// What kind of value a successful reply carried: `a JSON value`.
pub(crate) fn value_kind(value: &CommandValue) -> String {
    let what = match value {
        CommandValue::CredentialSecrets(_) => "credential",
        CommandValue::ResourceId(_) => "pane id",
        CommandValue::GroupId(_) => "group id",
        CommandValue::State(_) => "server state",
        CommandValue::Json(_) => "JSON",
        CommandValue::Bytes(_) => return "raw bytes".to_owned(),
        CommandValue::FileUpload(_) => "upload acknowledgement",
        CommandValue::FileChunk(_) => "file chunk",
        CommandValue::Checkout(_) => "checkout",
        CommandValue::AgentEndpoint(_) => "agent endpoint",
        CommandValue::ForwardOpened(_) => "forward id",
        CommandValue::ForwardChunk(_) => "forward chunk",
        CommandValue::ForwardListener(_) => "forward listener",
        CommandValue::ForwardListeners(_) => "forward listener list",
        CommandValue::OrganizationPage(_) => "organization page",
        CommandValue::Arrangement(_) => "arrangement",
        CommandValue::Committed(_) => "commit receipt",
        CommandValue::Delegation(_) => "delegated credential",
        _ => return "a value this build does not know".to_owned(),
    };
    format!("a {what} value")
}

/// Why `kill --server` did not stop the server: the refusal with its code,
/// or what kind of reply came instead of an acknowledgement.
pub(crate) fn shutdown_failure(outcome: &ShutdownOutcome) -> String {
    match outcome {
        ShutdownOutcome::Refused { code: c, message } => {
            format!("server refused to stop ({}): {message}", code(*c))
        }
        ShutdownOutcome::Unexpected(other) => {
            format!("the server answered SHUTDOWN with {}", kind(other))
        }
        ShutdownOutcome::Ok => "the server acknowledged SHUTDOWN".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A refused SHUTDOWN names the refusal's code, and an unexpected reply
    /// says what kind it was.
    #[test]
    fn a_failed_shutdown_names_the_code_or_the_reply_kind() {
        let refused = ShutdownOutcome::Refused {
            code: ErrorCode::PermissionDenied,
            message: "not the owner".to_owned(),
        };
        assert_eq!(
            shutdown_failure(&refused),
            "server refused to stop (permission denied): not the owner"
        );
        let odd =
            ShutdownOutcome::Unexpected(CommandResult::OkWith(CommandValue::Json("{}".to_owned())));
        assert_eq!(
            shutdown_failure(&odd),
            "the server answered SHUTDOWN with a JSON value"
        );
    }

    #[test]
    fn names_codes_in_words() {
        assert_eq!(code(ErrorCode::PermissionDenied), "permission denied");
        assert_eq!(code(ErrorCode::Unknown(300)), "code 300");
    }

    #[test]
    fn names_reply_kinds_without_debug_text() {
        assert_eq!(kind(&CommandResult::Ok), "a bare OK");
        assert_eq!(
            kind(&CommandResult::OkWith(CommandValue::Json("{}".to_owned()))),
            "a JSON value"
        );
        assert_eq!(
            kind(&CommandResult::error(ErrorCode::NotFound, "gone")),
            "an error (not found)"
        );
        assert_eq!(
            kind(&CommandResult::OkWith(CommandValue::Bytes(vec![1, 2]))),
            "raw bytes"
        );
    }
}
