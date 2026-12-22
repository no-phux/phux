//! `phux project` and `phux worktree`.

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

/// Manage git worktrees and their bound sessions
///
/// A worktree's session is the one made in its directory, whatever it is
/// called now. A new one is named after the directory; phux stores no
/// worktree state.
#[derive(Debug, Args)]
#[usage(
    example = "phux worktree new feature/login",
    example = "phux worktree list",
    example = "phux worktree open feature/login"
)]
pub(crate) struct WorktreeArgs {
    #[usage(subcommand)]
    pub(crate) action: WorktreeAction,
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

        /// Use declared native SDK integrations when the trusted recipe names
        /// them explicitly; raw terminal commands remain terminal commands.
        #[usage(long)]
        prefer_native: bool,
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
        session: String,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,

        #[usage(flatten)]
        remote: RemoteOpt,
    },

    /// Map a git repository and its checked-out worktrees
    ///
    /// A local repo operation: it never contacts a phux server and never
    /// creates or deletes a worktree. Agents use it to map checkouts to
    /// sessions before spawning or attaching work.
    Inspect {
        /// Path inside the repository or worktree to inspect.
        #[usage(default = ".")]
        path: std::path::PathBuf,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

/// `phux worktree <action>` — git worktrees and their sessions.
#[derive(Debug, Subcommands)]
pub(crate) enum WorktreeAction {
    /// List the repository's worktrees and their bound sessions
    ///
    /// The `bound` column reads `live` when a session by the derived name
    /// exists, `-` when it does not, and `?` when no server is running —
    /// "no server" and "no session" are different facts.
    #[usage(alias = "ls")]
    List {
        /// Path inside the repository or worktree to list from.
        #[usage(default = ".")]
        path: std::path::PathBuf,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },

    /// Create a worktree and a session rooted in it
    ///
    /// An existing local branch is checked out; a missing one is created,
    /// from `--from` when given and from the current HEAD otherwise. The
    /// worktree lands beside the repository as `<repo>-<branch>` unless
    /// `--path` says otherwise.
    New {
        /// Branch to check out, or to create when it does not exist.
        branch: String,

        /// Where to put the worktree. Defaults to a sibling of the repo.
        #[usage(long, value_name = "PATH")]
        path: Option<std::path::PathBuf>,

        /// Start point for a newly created branch (default: current HEAD).
        #[usage(long, value_name = "REF")]
        from: Option<String>,

        /// Session name, overriding the name derived from the path.
        #[usage(long, short = 's', value_name = "NAME")]
        session: Option<String>,

        /// Path inside the repository the worktree belongs to.
        #[usage(long, default = ".", value_name = "PATH")]
        repo: std::path::PathBuf,

        /// Attach to the new session instead of creating it headlessly.
        #[usage(long)]
        attach: bool,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long, conflicts("--attach"))]
        json: bool,

        /// Command to run in the new session instead of the default shell.
        #[usage(trailing_var_arg)]
        command: Vec<String>,
    },

    /// Open the session bound to an existing worktree, creating it if absent
    ///
    /// Idempotent: an already-live session is reported and left alone, so
    /// scripts and keybindings can call this without checking first. Refuses
    /// when a session made in another directory has the worktree's name.
    Open {
        /// Worktree path, branch, or derived session name.
        target: String,

        /// Path inside the repository the worktree belongs to.
        #[usage(long, default = ".", value_name = "PATH")]
        repo: std::path::PathBuf,

        /// Attach to the session instead of only reporting its name.
        #[usage(long)]
        attach: bool,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long, conflicts("--attach"))]
        json: bool,
    },

    /// Remove a worktree, killing the session bound to it first
    ///
    /// The session is killed before git runs, because a shell sitting in
    /// the directory holds it open. A session of the same name made elsewhere
    /// is left running. Refuses the worktree you are standing in, and one
    /// with several sessions. Also refuses to end a session that `phux worktree`
    /// did not make and that has another name (`--end-session`), to lose
    /// uncommitted work (`--discard-changes`), and to leave a session that may
    /// be the worktree's own.
    #[usage(alias = "rm")]
    Remove {
        /// Worktree path, branch, or derived session name.
        target: String,

        /// End the session made there, whatever its name and whoever made it.
        #[usage(long)]
        end_session: bool,

        /// Remove it although it has uncommitted or untracked files.
        #[usage(long)]
        discard_changes: bool,

        /// Both of these, and leave a session that may be its own running.
        #[usage(long)]
        force: bool,

        /// Path inside the repository the worktree belongs to.
        #[usage(long, default = ".", value_name = "PATH")]
        repo: std::path::PathBuf,

        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}
