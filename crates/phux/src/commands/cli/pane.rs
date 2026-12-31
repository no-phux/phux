//! `phux pane`.

use crate::commands::JsonOpt;
use usage::{Args, Subcommands};

/// Name a pane so a person or another agent can reach it.
#[derive(Debug, Args)]
#[usage(
    about = "Name a pane so a person or another agent can reach it",
    example = "phux pane link",
    example = "phux pane link box/@7"
)]
pub(crate) struct PaneArgs {
    #[usage(subcommand)]
    pub(crate) action: PaneAction,
}

/// `phux pane <action>`.
#[derive(Debug, Subcommands)]
pub(crate) enum PaneAction {
    /// Print a pane's `phux://pane/...` link
    ///
    /// Opening the link shows that pane in the desktop app. A pane on another
    /// computer keeps its host: `phux://pane/HOST/@N`. `--json` adds the id,
    /// which `phux snapshot` and the other verbs take.
    Link {
        #[usage(flatten)]
        json: JsonOpt,

        /// Target selector. Omit it inside a pane for that pane; elsewhere
        /// the default is the pane in front.
        #[usage(value_name = "TARGET", complete = crate::commands::completers::targets)]
        target: Option<String>,
    },
}
