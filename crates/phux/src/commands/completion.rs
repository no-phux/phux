//! `phux completion <SHELL>`: print a shell completion script, or install it.
//!
//! The script is a thin usage-rs shell that asks the live binary for
//! candidates, so completions follow the real CLI surface (hidden verbs and
//! flags are never offered). This never contacts a server.

use std::io::Write as _;
use std::process::ExitCode;

use usage::complete::Shell;
use usage::completion::Completion;

use crate::Cli;
use crate::output::{self, Severity};

/// Print the script on stdout, or with `--install` write it where the shell
/// looks and report the path on stderr.
#[allow(
    clippy::needless_pass_by_value,
    reason = "every verb entry point takes its parsed Args by value, as dispatch hands them over"
)]
pub(crate) fn run(args: crate::commands::CompletionArgs) -> ExitCode {
    let shell = Shell::from(args.shell);
    if !args.install {
        output::bytes(Cli::completion_script(shell).as_bytes());
        return ExitCode::SUCCESS;
    }
    let install = Completion {
        shell: shell.as_str().to_owned(),
        install: true,
        force: args.force,
    };
    let mut report = Vec::new();
    match install.run("phux", &mut report) {
        Ok(()) => {
            let _ = std::io::stderr().lock().write_all(&report);
            ExitCode::SUCCESS
        }
        Err(err) => {
            output::diagnostic(Severity::Error, format_args!("{err}"));
            ExitCode::FAILURE
        }
    }
}
