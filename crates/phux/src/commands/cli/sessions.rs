//! The `Sessions` verbs that list, create, and manage sessions.

use crate::commands::{EnvAssignment, JsonOpt, RemoteOpt};
use usage::Args;

/// List sessions
///
/// Prints one line per session: how many terminals run, and only what
/// needs you. Sessions that need you come first; past twenty lines the
/// quiet ones collapse into a count. `SESSION` lists that session's
/// terminals. Does not start a server: with none running it says so and
/// exits non-zero. `--json` is always complete.
#[derive(Debug, Args)]
pub(crate) struct LsArgs {
    /// List this session's terminals.
    #[usage(conflicts("--json", "--all"))]
    pub(crate) session: Option<String>,

    /// Show keys, lifetimes, windows, and runs; never collapse.
    #[usage(short = 'l', long, conflicts("--json"))]
    pub(crate) detail: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,

    /// List this machine and every registered host (`phux host ls`),
    /// grouped by machine. A host that does not answer is listed as
    /// unreachable. With `--json` the document is `phux.hosts/v1`.
    #[usage(short = 'a', long, conflicts("--remote"))]
    pub(crate) all: bool,
}

/// Create a session and attach to it
///
/// Starts a server if none is running. A name already in use is an error;
/// omit the name to take the configured `session-name-template`. The
/// session is persistent: it stays, empty, after its last process exits,
/// until `phux rm` or `phux kill` deletes it (`--ephemeral` ends it with
/// its last process instead).
///
/// With `--json`, creates the session without attaching and prints the
/// seed pane's id. `--json` requires an explicit `-s NAME`.
#[derive(Debug, Args)]
pub(crate) struct NewArgs {
    /// Session name. Omitted: the `session-name-template` (default: the
    /// cwd basename), disambiguated with a numeric suffix.
    #[usage(value_name = "NAME")]
    pub(crate) name: Option<String>,

    /// Session name in flag form, required by `--json`. An error if it
    /// conflicts with NAME.
    #[usage(short = 's', long = "session")]
    pub(crate) session: Option<String>,

    /// Working directory for the seed pane.
    #[usage(short = 'c', long = "cwd")]
    pub(crate) cwd: Option<std::path::PathBuf>,

    /// Emit stable, versioned JSON on stdout instead of the human view;
    /// on failure stderr carries one JSON error object. Requires `-s NAME`.
    #[usage(long, requires("--session"))]
    pub(crate) json: bool,

    /// Environment assignment for the seed process. Repeat for multiple
    /// variables. Headless `--json` mode only.
    #[usage(
        short = 'e',
        long = "env",
        value_name = "KEY=VALUE",
        requires("--json")
    )]
    pub(crate) env: Vec<EnvAssignment>,

    /// Make the create safe to retry: a repeat with the same key (32 hex
    /// digits) answers the first create's result instead of failing on
    /// the name. Headless `--json` mode only.
    #[usage(
        long = "idempotency-key",
        value_name = "HEX32",
        requires("--json"),
        conflicts("--empty")
    )]
    pub(crate) idempotency_key: Option<String>,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,

    /// Create the session with no process. Without `--json` the new
    /// session is attached and shows an empty state.
    #[usage(long, conflicts("--command", "--env", "--cwd", "--ephemeral"))]
    pub(crate) empty: bool,

    /// Make the session ephemeral: it ends when its last process exits.
    #[usage(long)]
    pub(crate) ephemeral: bool,

    /// Command (and arguments) to run in the seed pane instead of the
    /// default shell. Must follow `--`: `phux new work -- htop`.
    #[usage(double_dash = "required")]
    pub(crate) command: Vec<String>,
}

/// Kill a session, group, pane, or the server
///
/// `TARGET` uses the selector grammar (`phux help targets`):
/// `name`, `name:N`, `name:N.M`, `name:tag`, `@N`, `^key`, `#tag`, `.`.
/// A selector naming a whole session ends every member and deletes the
/// session; any other kills the Terminals it resolves to. `--server` stops
/// the server process instead (local socket only).
#[derive(Debug, Args)]
pub(crate) struct KillArgs {
    /// What to kill (selector).
    #[usage(group = "kill_what", required_unless = "--server")]
    pub(crate) target: Option<String>,
    /// Stop the running server, ending every session it holds. The next
    /// `phux attach`/`new` starts a fresh one.
    #[usage(long, group = "kill_what")]
    pub(crate) server: bool,

    /// Make the kill safe to retry: a repeat with the same key (32 hex
    /// digits) answers the first kill's result and kills nothing. The
    /// server must advertise `keyed_signal`.
    #[usage(long = "idempotency-key", value_name = "HEX32", conflicts("--server"))]
    pub(crate) idempotency_key: Option<String>,
    /// Kill without asking. Without it, `phux kill TARGET` asks on a
    /// terminal and refuses with exit 2 when stdin is not one. `--server`
    /// never asks.
    #[usage(long)]
    pub(crate) yes: bool,
    /// Emit a schema-versioned JSON result or error: `target`, and
    /// `killed`, the members a session kill ended (`null` for a pane kill).
    #[usage(long, conflicts("--server"))]
    pub(crate) json: bool,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Rename a session or a pane
///
/// `TARGET` is a session name, or a pane selector (`@N`, `name:N.M`, a
/// key `^ab23cd`) whose label to set. An unknown `TARGET`, or a session
/// `NEW_NAME` already in use, is an error.
#[derive(Debug, Args)]
pub(crate) struct RenameArgs {
    /// Current session name, or a pane selector.
    pub(crate) target: String,

    /// New name.
    pub(crate) new_name: String,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Lock a tab against closing
///
/// `TAB` is `SESSION:N` (0-based) or `SESSION:NAME`. A locked tab refuses
/// every close, from any client, until `phux unlock`. Killing the whole
/// session still ends it.
#[derive(Debug, Args)]
pub(crate) struct LockArgs {
    /// The tab: `SESSION:N` or `SESSION:NAME`.
    #[usage(value_name = "TAB")]
    pub(crate) target: String,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Unlock a tab so it can be closed again
///
/// `TAB` is `SESSION:N` (0-based) or `SESSION:NAME`, as for `phux lock`.
#[derive(Debug, Args)]
pub(crate) struct UnlockArgs {
    /// The tab: `SESSION:N` or `SESSION:NAME`.
    #[usage(value_name = "TAB")]
    pub(crate) target: String,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Remove a stopped pane, or delete an empty session
///
/// `TARGET` is a pane selector (`@N`, `name:N.M`, a key `^ab23cd`) whose
/// process has ended, or a session name with no members. A pane that
/// still runs, or a session that still has members, is refused: stop it
/// with `phux kill` first.
#[derive(Debug, Args)]
pub(crate) struct RmArgs {
    /// The pane or session to remove.
    pub(crate) target: String,
    /// Remove without asking. Without it, `phux rm` asks on a terminal and
    /// refuses with exit 2 when stdin is not one.
    #[usage(long)]
    pub(crate) yes: bool,
    /// Emit a schema-versioned JSON result or error.
    #[usage(long)]
    pub(crate) json: bool,
}

/// Start a stopped pane again
///
/// Starts a new run of `TARGET` through a current trusted host template.
/// An archived raw command requires `--approve-raw`: print its exact recipe
/// and explicitly confirm it on the local owner socket. Never replaces a
/// running or uncertain execution.
#[derive(Debug, Args)]
pub(crate) struct RelaunchArgs {
    /// The pane to start again.
    pub(crate) target: String,
    /// Review the complete raw archived recipe and explicitly approve this one
    /// operation interactively. Local owner only; never implied by --json.
    #[usage(long)]
    pub(crate) approve_raw: bool,
    /// Emit a schema-versioned JSON result or error.
    #[usage(long)]
    pub(crate) json: bool,
}

/// Relaunch every pane a server restart ended
///
/// Starts each pane whose process ended because the server stopped, and
/// each pane imported but never started, in its session and directory,
/// through a current trusted host template. A saved raw command no
/// template admits is refused; its line names `phux relaunch ^KEY
/// --approve-raw`. Prints one summary line plus one line per refused pane.
#[derive(Debug, Args)]
pub(crate) struct RestoreArgs {
    /// Only this session's panes.
    pub(crate) session: Option<String>,
    /// Print one line per pane, not a summary.
    #[usage(short = 'v', long)]
    pub(crate) verbose: bool,
    /// Print what each pane would run, including an escaped OSC 7577 command, and change nothing.
    #[usage(long)]
    pub(crate) dry_run: bool,
    /// Emit a schema-versioned JSON result or error.
    #[usage(long)]
    pub(crate) json: bool,
}

/// Put every pane in the session it belongs in
///
/// Groups panes into sessions by repository and task. The Jev model judges
/// each pane when `TYPESAFE_API_KEY` is set or `organize.jev-key-command`
/// prints a key (names, titles, directories, and repositories are sent,
/// never screen contents); otherwise, or with `--offline`, repository
/// matching decides. Moves change membership only; every process keeps
/// running. `--undo` reverses the last run.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent CLI flag per bool, as the verb declares them"
)]
#[derive(Debug, Args)]
pub(crate) struct OrganizeArgs {
    /// Only this session's panes may move.
    pub(crate) session: Option<String>,
    /// Print the plan without changing anything.
    #[usage(short = 'n', long)]
    pub(crate) dry_run: bool,
    /// Decide by repository matching only; send nothing off the machine.
    #[usage(long)]
    pub(crate) offline: bool,
    /// Confidence (0 to 1) a judgment needs to move a pane.
    #[usage(
        long,
        value_name = "P",
        default = "0.6",
        default_value_t = 0.6,
        validate = "float(value) >= 0 && float(value) <= 1",
        validate_error = "confidence must be between 0 and 1"
    )]
    pub(crate) min_confidence: f64,
    /// Reverse the last organize run.
    #[usage(long, conflicts("--dry-run", "--offline"))]
    pub(crate) undo: bool,
    /// Emit a schema-versioned JSON result or error.
    #[usage(long)]
    pub(crate) json: bool,
}
