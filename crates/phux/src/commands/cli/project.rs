//! `phux project`.

use crate::commands::RemoteOpt;
use usage::{Args, Subcommands};

/// Open a project session from a trusted recipe
///
/// A project is a checkout. `open` attaches to its session, building it
/// first from the checkout's `.phux/project.toml` recipe when it is not
/// running. A recipe runs only after its exact bytes are approved on this
/// machine (`trust`); a live session's recipe is never rerun.
/// `[[projects]]` entries in config.toml name checkouts.
#[derive(Debug, Args)]
#[usage(
    example = "phux project open",
    example = "phux project open api",
    example = "phux project trust",
    example = "phux project list"
)]
pub(crate) struct ProjectArgs {
    #[usage(subcommand)]
    pub(crate) action: ProjectAction,
}

/// `phux project <action>` — named checkouts and trusted recipes.
#[derive(Debug, Subcommands)]
pub(crate) enum ProjectAction {
    /// Attach to a project's session, building it from its recipe if absent
    ///
    /// TARGET is a `[[projects]]` name or a directory (default: the current
    /// one). An unapproved recipe must be approved at the terminal; without
    /// one, or with `--json`, it is refused (exit 2) until `phux project
    /// trust`. No recipe opens one shell at the root. With `--json`, the
    /// session is built without attaching and its document printed.
    Open {
        /// Project name or directory.
        #[usage(complete = crate::commands::completers::projects)]
        target: Option<String>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// List the `[[projects]]` catalog and whether each session is open
    #[usage(alias = "ls")]
    List {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Write a starter `.phux/project.toml` into a checkout
    ///
    /// Refuses to overwrite an existing recipe. The starter is approved as
    /// written; editing it makes it untrusted until `phux project trust`.
    Init {
        /// Project name or directory (default: the current one).
        #[usage(complete = crate::commands::completers::projects)]
        target: Option<String>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Validate a recipe and approve its exact bytes on this machine
    ///
    /// The approval covers every worktree of the same repository and ends
    /// the moment one byte of the recipe changes.
    Trust {
        /// Project name or directory (default: the current one).
        #[usage(complete = crate::commands::completers::projects)]
        target: Option<String>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Withdraw this machine's approval of a recipe
    Untrust {
        /// Project name or directory (default: the current one).
        #[usage(complete = crate::commands::completers::projects)]
        target: Option<String>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Report whether a recipe is approved: exit 0 trusted, 1 untrusted or
    /// absent, 2 undeterminable
    Status {
        /// Project name or directory (default: the current one).
        #[usage(complete = crate::commands::completers::projects)]
        target: Option<String>,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Link a session into a named project, on any machine
    ///
    /// The link is stored on the server that owns SESSION and files
    /// sessions under their project name across hosts, outranking the
    /// session's git repository. Relinking replaces the link.
    Link {
        /// Session name or key (`^ab23cd`).
        #[usage(complete = crate::commands::completers::sessions)]
        session: String,

        /// Project name (at most 256 bytes, no control characters).
        name: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,

        #[usage(flatten)]
        remote: RemoteOpt,
    },

    /// Clear a session's project link; it sorts by its repository again
    ///
    /// Only the link is cleared, never the free-text project a recipe or
    /// archive recorded.
    Unlink {
        /// Session name or key (`^ab23cd`).
        #[usage(complete = crate::commands::completers::sessions)]
        session: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,

        #[usage(flatten)]
        remote: RemoteOpt,
    },
}
