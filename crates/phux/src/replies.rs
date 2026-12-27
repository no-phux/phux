//! Server replies in human words, for errors that must name a refusal's
//! code or say what an unexpected reply was without dumping it as Rust
//! `Debug` text (`docs/cli-style.md#errors`).

#[cfg(test)]
mod tests {
    use super::*;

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
