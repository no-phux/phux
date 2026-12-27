//! The names a session may be given.

pub use phux_core::session_name::{MAX_SESSION_NAME_BYTES, SessionNameError, check_session_name};

#[cfg(test)]
mod tests {
    use phux_core::session_name::check_session_name_text;

    use super::*;

    /// `phux rename work ""` once renamed the session to the empty string,
    /// and `x:y` or `@3` made a session no selector could reach again.
    #[test]
    fn a_name_no_selector_can_address_is_refused() {
        for (new_name, refusal) in [
            ("", SessionNameError::Empty),
            ("  ", SessionNameError::Empty),
            (".", SessionNameError::Reserved(".".to_owned())),
            ("=", SessionNameError::Reserved("=".to_owned())),
            ("@3", SessionNameError::LeadingSigil('@')),
            ("#tag", SessionNameError::LeadingSigil('#')),
            ("%agent", SessionNameError::LeadingSigil('%')),
            ("^abcdef", SessionNameError::LeadingSigil('^')),
            ("x:y", SessionNameError::Colon),
            ("devbox/@7", SessionNameError::SatelliteId),
            ("a\nb", SessionNameError::ControlCharacter),
            ("a\0b", SessionNameError::ControlCharacter),
            ("a\u{7f}", SessionNameError::ControlCharacter),
            ("a\u{85}", SessionNameError::ControlCharacter),
        ] {
            assert_eq!(check_session_name(new_name), Err(refusal), "{new_name:?}");
        }
        for fine in [".config", "a.b", "a/b", "a b", "work-2", "x@y", "a=b"] {
            assert_eq!(check_session_name(fine), Ok(()), "{fine:?}");
        }
        let at_limit = "a".repeat(MAX_SESSION_NAME_BYTES);
        assert_eq!(check_session_name(&at_limit), Ok(()));
        assert_eq!(
            check_session_name(&format!("{at_limit}a")),
            Err(SessionNameError::TooLong)
        );
        // An existing name is judged by the text rule only.
        assert_eq!(check_session_name_text("x:y"), Ok(()));
        assert_eq!(
            check_session_name_text("a\tb"),
            Err(SessionNameError::ControlCharacter)
        );
    }
}
