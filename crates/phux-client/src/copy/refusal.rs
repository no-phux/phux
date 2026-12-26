//! What a copy makes of the server's refusals.

use phux_protocol::wire::frame::{ErrorCode, UPLOAD_CHUNK_RETRY_TEXT};

use super::CopyError;

pub(super) fn refused(code: Option<ErrorCode>, message: &str) -> CopyError {
    CopyError::Refused {
        code,
        message: message.to_owned(),
    }
}

/// Whether `phux cp` should send the same chunk again.
///
/// Only the worker-budget text is retryable. Satellite-link saturation,
/// a full operation record, and bulk-command capacity are permanent for
/// this transfer.
pub(crate) fn retries_copy_refusal(code: ErrorCode, message: &str) -> bool {
    code == ErrorCode::ResourceExhausted && message.contains(UPLOAD_CHUNK_RETRY_TEXT)
}

/// `UNSUPPORTED_SATELLITE_ROUTE` is the wire name. Other codes keep the
/// server's message, which already says what was refused.
pub(super) fn surface(code: ErrorCode, message: &str) -> String {
    if code == ErrorCode::UnsupportedSatelliteRoute {
        format!("UNSUPPORTED_SATELLITE_ROUTE: {message}")
    } else {
        message.to_owned()
    }
}
