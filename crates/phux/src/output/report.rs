//! `--json` for verbs whose result is a few sentences of prose.
//!
//! Setup and teardown verbs (`service install`, `omarchy setup`, `config
//! init`) tell a person what they changed, line by line. Under `--json` the
//! same lines become one document, so a script gets a parseable success and
//! the stable error contract on failure without every verb growing a second
//! renderer:
//!
//! ```json
//! {"schema_version":1,"command":"service install","ok":true,"lines":["..."]}
//! ```

use std::cell::RefCell;
use std::process::ExitCode;

thread_local! {
    /// Stdout this thread's verb wrote while being reported as JSON.
    static CAPTURED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Whether this thread's stdout is being collected for a report.
pub(super) fn capturing() -> bool {
    CAPTURED.with(|captured| captured.borrow().is_some())
}

/// Keep `text` for the report being collected.
pub(super) fn capture(text: &str) {
    CAPTURED.with(|captured| {
        if let Some(buffer) = captured.borrow_mut().as_mut() {
            buffer.push_str(text);
        }
    });
}

/// Run `verb`. Without `json` it prints as always. With `json` its stdout
/// is collected: success prints the lines as one document; a failure
/// prints nothing on stdout, and a failure the verb reported only as prose
/// on stdout becomes the error document (`output::machine`).
pub(crate) fn prose_as_json(
    json: bool,
    command: &str,
    verb: impl FnOnce() -> ExitCode,
) -> ExitCode {
    if !json {
        return verb();
    }
    let (code, text) = collect(verb);
    let lines = lines(&text);
    if code != ExitCode::SUCCESS {
        super::machine::fail_with_prose(&lines);
        return code;
    }
    super::json(&document(command, &lines))
}

/// Run `verb` with this thread's stdout collected instead of written.
fn collect(verb: impl FnOnce() -> ExitCode) -> (ExitCode, String) {
    CAPTURED.with(|captured| *captured.borrow_mut() = Some(String::new()));
    let code = verb();
    let text = CAPTURED
        .with(|captured| captured.borrow_mut().take())
        .unwrap_or_default();
    (code, text)
}

/// The non-blank lines of `text`, trailing space trimmed.
fn lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect()
}

fn document(command: &str, lines: &[&str]) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "command": command,
        "ok": true,
        "lines": lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verbs_stdout_is_collected_and_capture_ends_with_it() {
        let (code, text) = collect(|| {
            // `outln!`/`out!` expand to these; the macros are declared after
            // this module.
            crate::output::line(format_args!("Removed {}", "/tmp/unit"));
            crate::output::line(format_args!(""));
            crate::output::fragment(format_args!("done"));
            ExitCode::SUCCESS
        });
        assert_eq!(code, ExitCode::SUCCESS);
        assert_eq!(text, "Removed /tmp/unit\n\ndone");
        assert!(!capturing(), "capture must end with the verb");
    }

    #[test]
    fn the_document_names_the_verb_and_keeps_only_real_lines() {
        let doc = document(
            "service uninstall",
            &lines("Removed a  \n\n  \nNo unit at b\n"),
        );
        assert_eq!(
            doc,
            serde_json::json!({
                "schema_version": 1,
                "command": "service uninstall",
                "ok": true,
                "lines": ["Removed a", "No unit at b"],
            })
        );
    }
}
