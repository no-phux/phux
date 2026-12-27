use usage::{Args, Subcommands};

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
