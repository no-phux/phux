//! Programs that make blocks on a 2.0 server.

use usage::{Args, Subcommands};

/// Run a creator as a program of its own
#[derive(Debug, Args)]
#[usage(example = "phux creator run -- ./my-creator --config creator.json")]
pub(crate) struct CreatorArgs {
    #[usage(subcommand)]
    pub(crate) action: CreatorAction,
}

#[derive(Debug, Subcommands)]
pub(crate) enum CreatorAction {
    /// Join PROGRAM's stdin and stdout to the server's creator door
    ///
    /// The connection carries bytes without interpreting them. PROGRAM's stderr
    /// stays here. If the server goes away, PROGRAM is stopped and started again
    /// when it returns. If the server lets the program go, this command stops.
    /// PROGRAM's own exit code is this command's exit code.
    Run {
        /// Executable and its literal arguments, after an optional `--`.
        #[usage(value_name = "PROGRAM", trailing_var_arg, required)]
        program: Vec<std::ffi::OsString>,
    },
    /// Hold the texts and pictures that are tiles of the server
    ///
    /// Showing one starts this. It goes on while there is one, also when the
    /// server is upgraded, and ends a minute after the last one was closed.
    Document,
    /// Hold the browser pages of the server, each in a browser of its own
    ///
    /// Opening a page starts this. It goes on while there is a page, also when
    /// the server is upgraded, and ends a minute after the last one was closed.
    /// To end it sooner, close the pages. When it ends, so do their browsers.
    Page,
    /// Hold the desktop apps and the screens that are tiles of the server
    ///
    /// Opening one starts this. On Linux an app needs `sway`. It goes on while
    /// there is one, also when the server is upgraded, and ends a minute after
    /// the last one was closed. When it ends, so do the apps that it opened.
    Window,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_needs_a_program_and_leaves_its_flags_alone() {
        let argv = |args: &[&str]| {
            ["phux", "creator", "run"]
                .iter()
                .chain(args)
                .map(|arg| (*arg).to_owned())
                .collect::<Vec<_>>()
        };
        assert!(crate::parse_cli(argv(&[])).is_err());
        let cli = crate::parse_cli(argv(&["--", "creator", "--version", "two words"]));
        let expected = ["creator", "--version", "two words"].map(std::ffi::OsString::from);
        assert!(matches!(
            cli.map(|cli| cli.command),
            Ok(Some(crate::commands::Command::Creator(CreatorArgs {
                action: CreatorAction::Run { program },
            }))) if program == expected
        ));
    }
}
