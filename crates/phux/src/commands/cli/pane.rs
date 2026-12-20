//! `phux pane`.

use crate::commands::JsonOpt;
use usage::{Args, Subcommands};

/// Name a pane so a person or another agent can reach it.
#[derive(Debug, Args)]
#[usage(
    about = "Name a pane so a person or another agent can reach it",
    example = "phux pane link",
    example = "phux pane link work:1.0"
)]
pub(crate) struct PaneArgs {
    #[usage(subcommand)]
    pub(crate) action: PaneAction,
}

#[derive(Debug, Subcommands)]
pub(crate) enum PaneAction {
    /// Print a pane's `phux://pane/...` link
    ///
    /// Opening the link shows that pane in the desktop app. A pane on a hub's
    /// linked machine keeps its host: `phux://pane/HOST/@N`. `--json` adds
    /// the id, which `phux snapshot` and the other verbs take.
    Link {
        #[usage(flatten)]
        json: JsonOpt,

        /// Target selector. Omit it inside a pane for that pane; elsewhere
        /// the default is the most-recently-focused pane.
        #[usage(value_name = "TARGET", complete = crate::commands::completers::targets)]
        target: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Command;

    #[test]
    fn link_takes_an_optional_target_and_json() {
        let parsed =
            crate::parse_cli(["phux", "pane", "link", "--json", "@7"]).map(|cli| cli.command);
        assert!(matches!(
            parsed,
            Ok(Some(Command::Pane(PaneArgs {
                action: PaneAction::Link {
                    json: JsonOpt { json: true },
                    target: Some(target),
                },
            }))) if target == "@7"
        ));
        assert!(crate::parse_cli(["phux", "pane", "link"]).is_ok());
        assert!(crate::parse_cli(["phux", "pane"]).is_err());
    }
}
