use std::io::Read;

use crate::commands::json_err::{Refusal, codes};

/// [`payload_from`] with this process's stdin.
pub(crate) fn payload(text: Option<String>) -> Result<Vec<u8>, Refusal> {
    payload_from(text, &mut std::io::stdin().lock()).map_err(|err| {
        Refusal::new(
            codes::IO,
            format!("cannot read paste payload from stdin: {err}"),
            "pass the text as an argument, or pipe it on stdin",
            crate::exit_codes::EXIT_FAILURE,
        )
    })
}

/// The paste payload: `TEXT`, else every raw byte of stdin (not necessarily
/// UTF-8, trailing newlines included).
fn payload_from(text: Option<String>, stdin: &mut impl Read) -> std::io::Result<Vec<u8>> {
    if let Some(text) = text {
        Ok(text.into_bytes())
    } else {
        let mut buf = Vec::new();
        stdin.read_to_end(&mut buf)?;
        Ok(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_argument_wins_over_stdin() {
        let mut stdin: &[u8] = b"stdin must not be read";
        let payload = payload_from(Some("from the arg".to_owned()), &mut stdin).unwrap();
        assert_eq!(payload, b"from the arg");
        assert_eq!(
            stdin, b"stdin must not be read",
            "TEXT form must not consume stdin",
        );
    }

    #[test]
    fn omitted_text_reads_all_of_stdin() {
        let mut stdin: &[u8] = b"line one\nline two\n";
        let payload = payload_from(None, &mut stdin).unwrap();
        assert_eq!(payload, b"line one\nline two\n");
        assert!(stdin.is_empty(), "stdin must be drained");
    }
}
