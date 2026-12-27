//! `phux clipboard`: copy to or paste from the clipboard of the person typing
//! in this pane (`docs/scripting.md#the-clipboard`).

use std::io::{Read as _, Write as _};

use phux_protocol::wire::frame::MAX_CLIPBOARD_TEXT;

use crate::commands::json_err::{Refusal, codes};
use crate::exit_codes::EXIT_FAILURE;

/// Print what was on the clipboard, and nothing else.
pub(crate) fn prints(text: &[u8]) -> Result<(), Refusal> {
    let mut out = std::io::stdout().lock();
    out.write_all(text)
        .and_then(|()| out.flush())
        .map_err(|err| refused(codes::TRANSPORT, &err.to_string()))
}

/// Standard input as the text to copy: UTF-8, at most `MAX_CLIPBOARD_TEXT`.
pub(crate) fn stdin_text() -> Result<String, Refusal> {
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_CLIPBOARD_TEXT).unwrap_or(u64::MAX) + 1;
    std::io::stdin()
        .lock()
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|err| refused(codes::TRANSPORT, &format!("reading standard input: {err}")))?;
    if bytes.len() > MAX_CLIPBOARD_TEXT {
        return Err(refused(
            codes::INPUT_TOO_LARGE,
            "standard input is over 1 MiB",
        ));
    }
    String::from_utf8(bytes).map_err(|_| refused(codes::USAGE_ERROR, "standard input is not UTF-8"))
}

fn refused(code: &'static str, message: &str) -> Refusal {
    Refusal::new(code, message, "", EXIT_FAILURE)
}
