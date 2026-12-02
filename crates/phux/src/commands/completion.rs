//! `phux completion <SHELL>` — emit a shell completion script on stdout.
//!
//! The script is a thin usage-rs shell that asks the live binary for
//! candidates, so completions follow the real CLI surface (hidden verbs and
//! flags are never offered). This never contacts a server.

use std::process::ExitCode;

use crate::Cli;

/// Render the completion script for the shell to stdout.
#[allow(
    clippy::needless_pass_by_value,
    reason = "every verb entry point takes its parsed Args by value, as dispatch hands them over"
)]
pub(crate) fn run(args: crate::commands::CompletionArgs) -> ExitCode {
    crate::output::bytes(Cli::completion_script(args.shell.into()).as_bytes());
    ExitCode::SUCCESS
}
