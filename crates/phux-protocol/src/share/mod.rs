//! `SHARE` (command tag `0x59`), behind `features_ext2.SHARE`, and the
//! folder-scoped share grant.
//!
//! One command carries a JSON [`ShareRequest`]. The server answers a JSON
//! [`ShareAnswer`] in [`CommandValue::Json`](crate::wire::frame::CommandValue::Json).
//! The bit is advertised unless `[share] enabled` is false. Paths are
//! share-relative [`SharePath`](path::SharePath)s.
//!
//! A [`ShareScope`] names one share folder and nothing else. It is not a
//! terminal scope, and this module has no conversion into one.

pub mod path;
mod request;
mod scope;

pub use request::{
    DEFAULT_SHARE_CHANGES, GrepHit, MAX_GREP_CONTEXT, MAX_GREP_MATCHES, MAX_GREP_OUTPUT,
    MAX_SHARE_CHANGES, MAX_SHARE_DATA, MAX_SHARE_FILE, MAX_SHARE_LIST, MAX_SHARE_REQUEST_BYTES,
    MAX_SHARE_WAIT_SECS, ShareAnswer, ShareChange, ShareChangeOp, ShareCode, ShareEntry,
    ShareRequest,
};
pub use scope::{
    MAX_SHARE_NAME_BYTES, MAX_SHARE_PREFIX_BYTES, ShareAccess, ShareError, ShareGrammarError,
    ShareName, SharePath, ShareScope,
};

/// Encode a request. These records serialize.
pub(crate) fn encode_request(request: &ShareRequest) -> Vec<u8> {
    serde_json::to_vec(request).unwrap_or_default()
}

/// Why a share JSON body was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShareDecodeError {
    /// The body is larger than [`MAX_SHARE_REQUEST_BYTES`].
    TooLarge,
    /// The body is not a share request this build knows.
    Invalid,
    /// A field or operation this build does not know.
    Unsupported,
}

pub(crate) fn decode_request(bytes: &[u8]) -> Result<ShareRequest, ShareDecodeError> {
    if bytes.len() > MAX_SHARE_REQUEST_BYTES {
        return Err(ShareDecodeError::TooLarge);
    }
    serde_json::from_slice(bytes).map_err(|error| {
        if crate::wire::error::names_unknown_json(&error.to_string()) {
            ShareDecodeError::Unsupported
        } else {
            ShareDecodeError::Invalid
        }
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn a_request_round_trips_through_json() {
        let request = ShareRequest::Write {
            path: "notes/today".to_owned(),
            if_absent: true,
            idempotency_key: Some("k".to_owned()),
            upload_id: None,
            offset: 0,
            data: vec![1, 2, 3],
            end: true,
            base_rev: Some(0),
        };
        let bytes = encode_request(&request);
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("write JSON");
        assert!(value.get("upload_id").is_none());
        let back = decode_request(&bytes).expect("round trip");
        assert_eq!(back, request);
        let answer = ShareAnswer::Error {
            code: ShareCode::NotFound,
            detail: None,
            current_rev: None,
            current_sha: None,
        };
        let too_large = ShareAnswer::Error {
            code: ShareCode::TooLarge,
            detail: Some("file limit is 4 bytes".to_owned()),
            current_rev: None,
            current_sha: None,
        };
        let encoded = serde_json::to_string(&too_large).expect("detail");
        assert!(encoded.contains("too_large"), "{encoded}");
        assert!(encoded.contains("file limit is 4 bytes"), "{encoded}");
        let back: ShareAnswer = serde_json::from_str(&encoded).expect("detail back");
        assert_eq!(back, too_large);
        let bytes = serde_json::to_vec(&answer).expect("answer");
        let text = String::from_utf8(bytes).expect("utf-8");
        assert!(text.contains("not_found"), "{text}");
    }

    #[test]
    fn a_change_feed_request_round_trips() {
        let request = ShareRequest::Changes {
            after: 4,
            wait_secs: 60,
            limit: 10,
        };
        let back = decode_request(&encode_request(&request)).expect("round trip");
        assert_eq!(back, request);
        let answer = ShareAnswer::CursorExpired { oldest: 9 };
        let text = serde_json::to_string(&answer).expect("answer");
        assert!(text.contains("cursor_expired"), "{text}");
        assert!(text.contains("\"oldest\":9"), "{text}");
    }
}
