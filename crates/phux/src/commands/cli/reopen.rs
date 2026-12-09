//! `phux reopen`.

use usage::Args;

/// Bring back the pane, tab or session closed last.
#[derive(Debug, Args)]
#[usage(
    about = "Bring back the pane, tab or session closed last",
    long_about = "Bring back the pane, tab or session closed last\n\n\
            A close from an app that offers Undo Close keeps the program running, \
            with its scrollback, for that app's time limit. Until then this puts it \
            back where it stood and prints a pane it brought back. Exits 1 when \
            nothing is left to reopen.",
    example = "phux reopen"
)]
pub(crate) struct ReopenArgs {
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

#[cfg(test)]
mod tests {
    use crate::commands::Command;

    #[test]
    fn reopen_parses_bare_and_nothing_else() {
        let cli = crate::parse_cli(["phux", "reopen"]).expect("reopen");
        assert!(matches!(cli.command, Some(Command::Reopen(_))));
        let cli = crate::parse_cli(["phux", "reopen", "--json"]).expect("json");
        assert!(matches!(cli.command, Some(Command::Reopen(args)) if args.json));
        assert!(crate::parse_cli(["phux", "reopen", "x"]).is_err());
    }
}
