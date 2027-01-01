//! The stable JSON error contract shared by every `--json` verb (ADR-0065
//! §4): a failure is one JSON line on stderr, stdout stays empty, and exit
//! codes are unchanged (`0` success, `1` miss / no server, `2` refusal / usage,
//! `4` server timed out / unreachable, `124`/`125` timeouts):
//!
//! ```json
//! {"schema_version":1,"error":{"code":"no_server","message":"..."},"remedy":"...","exit_code":1}
//! ```
//!
//! Without `--json` the same failure prints the shared human error label and
//! indented hints; message values and machine documents remain unchanged.
//! The document, its [`CliError`], and the closed `code` vocabulary in
//! [`codes`] live in [`phux_client::contract`], shared with MCP; consumers
//! read `docs/scripting.md#json-output-and-errors`.

use std::process::ExitCode;

#[cfg(test)]
pub(crate) use phux_client::contract::error_document;
pub(crate) use phux_client::contract::{
    ERROR_SCHEMA_VERSION, codes, error_line, socket_denied_remedy,
};

/// One CLI failure: the shared [`phux_client::contract::Refusal`], under the
/// name the CLI's verbs already use.
pub(crate) type CliError = phux_client::contract::Refusal;

/// A verb's failure decided in one place: the error document, the status
/// to exit with, and, when the prose a human reads is not the document's
/// message and remedy, the lines printed instead.
#[derive(Debug)]
pub(crate) struct Refusal {
    /// Boxed so a `Result<_, Refusal>` stays small on the happy path.
    pub(crate) err: Box<CliError>,
    pub(crate) exit: u8,
    /// The human rendering, first line the error and the rest hints, when it
    /// differs from `err`. `None` prints `err` itself.
    human: Option<Vec<String>>,
}

impl Refusal {
    pub(crate) fn new(
        code: &'static str,
        message: impl Into<String>,
        remedy: impl Into<String>,
        exit: u8,
    ) -> Self {
        Self::from_error(CliError::new(code, message, remedy), exit)
    }

    /// Refuse with an error built elsewhere.
    pub(crate) fn from_error(err: CliError, exit: u8) -> Self {
        Self {
            err: Box::new(err),
            exit,
            human: None,
        }
    }

    /// Print `lines` instead of the document without `--json`: the
    /// verb-specific prose a human has always read for this failure.
    pub(crate) fn with_human(mut self, lines: Vec<String>) -> Self {
        self.human = Some(lines);
        self
    }

    /// Attach what a retry needs to know to the error document.
    pub(crate) fn with_recovery(mut self, recovery: phux_client::recovery::Recovery) -> Self {
        self.err = Box::new(self.err.with_recovery(recovery));
        self
    }

    /// Report on the verb's own channels and return the exit code.
    pub(crate) fn emit(&self, json: bool) -> ExitCode {
        match (&self.human, json) {
            (Some(lines), false) => {
                crate::output::error_block(lines.iter().map(String::as_str));
                ExitCode::from(self.exit)
            }
            _ => emit(json, &self.err, self.exit),
        }
    }
}

/// Report `err` on stderr (one JSON line under `json`, prose plus indented
/// remedy otherwise) and return the exit code. stdout is never touched.
pub(crate) fn emit(json: bool, err: &CliError, exit_code: u8) -> ExitCode {
    if json {
        // One unstyled JSON document is the stderr protocol, carrying any
        // warnings the verb raised before it failed.
        eprintln!("{}", crate::output::error_document(err, exit_code));
    } else {
        error!("{}", err.message);
        if !err.remedy.is_empty() {
            for line in err.remedy.lines() {
                hint!("{line}");
            }
        }
    }
    ExitCode::from(exit_code)
}

