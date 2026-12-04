//! A producer's failure in the CLI's JSON error contract
//! (`docs/scripting.md#json-output-and-errors`): the closed `code`
//! vocabulary is [`phux_client::contract::codes`], and the installed
//! [`crate::Cli`] renders and reports it.

use std::process::ExitCode;

pub(crate) use phux_client::contract::codes;

/// One failure: its `code`, what happened, what to do, and the exit status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
    pub remedy: String,
    pub exit: u8,
}

impl Refusal {
    pub(crate) fn new(
        code: &'static str,
        message: impl Into<String>,
        remedy: impl Into<String>,
        exit: u8,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            remedy: remedy.into(),
            exit,
        }
    }

    /// Report on the CLI's channels and return the exit status.
    pub(crate) fn emit(&self, json: bool) -> ExitCode {
        crate::cli::refuse(self, json)
    }
}
