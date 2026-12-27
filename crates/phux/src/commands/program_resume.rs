//! The escaped OSC 7577 commands a server is holding. The index is global
//! metadata; it never contains the per-pane token.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_escapes_nothing_further_and_names_an_untrusted_record() {
        let line = ResumeLine {
            command: "nvim -S '\\u{202e}evil'".into(),
            trusted: false,
            tried: false,
        };
        assert_eq!(line.display(), "resume untrusted: nvim -S '\\u{202e}evil'");
        let parsed = parse(
            br#"{"abc":{"command":"sleep 30","trusted":true,"tried":false},"tok":{"command":"no"}}"#,
        );
        assert_eq!(parsed["abc"].command, "sleep 30");
        assert!(parsed["abc"].trusted);
        assert!(!parsed["tok"].trusted);
    }
}
