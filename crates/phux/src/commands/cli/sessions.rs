//! The `Sessions` verbs that list, create, and manage sessions.

use crate::commands::{EnvAssignment, JsonOpt, RemoteOpt};
use usage::Args;

/// List sessions
///
/// Prints one line per session: how many panes run, and only what needs
/// you. Sessions that need you come first; on a terminal, past twenty
/// lines the quiet ones collapse into a count (a pipe gets every line).
/// `SESSION` lists that session's panes. Does not start a server: with
/// none running it says so and exits non-zero. `--json` includes pane
/// details when given `SESSION` or `--detail`.
#[derive(Debug, Args)]
#[usage(
    example = "phux ls",
    example = "phux ls -l work",
    example = "phux ls --all",
    example = "phux ls -q",
    after_help = "See also: `phux status` reports on the server itself."
)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one independent CLI flag per bool, as the verb declares them"
)]
pub(crate) struct LsArgs {
    /// List this session's panes.
    #[usage(conflicts("--all"))]
    pub(crate) session: Option<String>,

    /// Show keys, lifetimes, tabs, and runs; never collapse.
    #[usage(short = 'l', long)]
    pub(crate) detail: bool,

    /// Print only names, one per line: session names, a SESSION's pane
    /// ids (`@N`), or with `--all` `HOST<TAB>SESSION`.
    #[usage(short = 'q', long, conflicts("--json", "--detail"))]
    pub(crate) quiet: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,

    /// List this machine and every registered host (`phux host ls`),
    /// grouped by machine. A host that does not answer is listed as
    /// unreachable.
    #[usage(short = 'a', long, conflicts("--remote"))]
    pub(crate) all: bool,

    /// Add each terminal's `process` to `--json`: the foreground process
    /// group's id, start time and name, as `phux resource show` reports
    /// them. Reads every pane's state, so it costs one request per pane.
    #[usage(long, requires("--json"), conflicts("--all"))]
    pub(crate) process: bool,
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
#[usage(
    example = "phux new work",
    example = "phux new work -- htop",
    example = "phux new --json -s build -c /tmp"
)]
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

    /// Print JSON instead of text (`phux help json`).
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

/// Kill a session, tab, pane, or the server
///
/// `TARGET` uses the selector grammar (`phux help targets`):
/// `name`, `name:N`, `name:N.M`, `name:tag`, `@N`, `^key`, `#tag`, `.`.
/// A selector naming a whole session ends every pane in it and deletes the
/// session; any other kills the panes it resolves to. `--server` stops
/// the server process instead (local socket only).
#[derive(Debug, Args)]
#[usage(
    example = "phux kill work:1.0",
    example = "phux kill --yes work",
    example = "phux kill --server",
    after_help = "See also: `phux rm` removes a pane that has already stopped."
)]
pub(crate) struct KillArgs {
    /// What to kill (selector).
    #[usage(complete = crate::commands::completers::targets, group = "kill_what")]
    pub(crate) target: Option<String>,
    /// Stop the running server, ending every session it holds. The next
    /// `phux attach`/`new` starts a fresh one. Cannot combine with `--json`.
    #[usage(long, group = "kill_what")]
    pub(crate) server: bool,

    /// Make the kill safe to retry: a repeat with the same key (32 hex
    /// digits) answers the first kill's result and kills nothing. Needs a
    /// server new enough to keep the key.
    #[usage(long = "idempotency-key", value_name = "HEX32", conflicts("--server"))]
    pub(crate) idempotency_key: Option<String>,
    /// Kill without asking. Without it, `phux kill TARGET` asks on a
    /// terminal and refuses with exit 2 when stdin is not one. `--server`
    /// never asks.
    #[usage(long)]
    pub(crate) yes: bool,
    /// Print JSON instead of text (`phux help json`).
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
#[usage(example = "phux rename work build", example = "phux rename @7 server")]
pub(crate) struct RenameArgs {
    /// Current session name, or a pane selector.
    #[usage(complete = crate::commands::completers::targets)]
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
#[usage(example = "phux lock work:1", example = "phux lock work:editor")]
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
#[usage(example = "phux unlock work:1", example = "phux unlock work:editor")]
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
/// process has ended, or a session name with no panes. A pane that still
/// runs, or a session that still has panes, is refused: stop it with
/// `phux kill` first.
#[derive(Debug, Args)]
#[usage(
    example = "phux rm @7",
    example = "phux rm --yes work",
    after_help = "See also: `phux kill` stops a pane or session that still runs."
)]
pub(crate) struct RmArgs {
    /// The pane or session to remove.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,
    /// Remove without asking. Without it, `phux rm` asks on a terminal and
    /// refuses with exit 2 when stdin is not one.
    #[usage(long)]
    pub(crate) yes: bool,
    /// Print JSON instead of text (`phux help json`).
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
#[usage(
    example = "phux relaunch @7",
    example = "phux relaunch --approve-raw ^3f9a2c",
    after_help = "See also: `phux restore` relaunches every pane a server restart ended, and `phux mission restore` brings back an archived task."
)]
pub(crate) struct RelaunchArgs {
    /// The pane to start again.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,
    /// Review the complete raw archived recipe and explicitly approve this one
    /// operation interactively. Local owner only; never implied by --json.
    #[usage(long)]
    pub(crate) approve_raw: bool,
    /// Print JSON instead of text (`phux help json`).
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
#[usage(
    example = "phux restore",
    example = "phux restore --dry-run work",
    after_help = "See also: `phux relaunch` starts one stopped pane, and `phux mission restore` brings back an archived task."
)]
pub(crate) struct RestoreArgs {
    /// Only this session's panes.
    pub(crate) session: Option<String>,
    /// Print one line per pane, not a summary.
    #[usage(short = 'v', long)]
    pub(crate) verbose: bool,
    /// Print what each pane would run, including an escaped OSC 7577 command, and change nothing.
    #[usage(long)]
    pub(crate) dry_run: bool,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// Put every pane in the session it belongs in
///
/// Sorts panes into sessions by repository and task. Repository matching
/// decides unless `organize.jev = true`; then the Jev model judges each
/// pane with the key from `TYPESAFE_API_KEY` or `organize.jev-key-command`
/// (names, titles, directories, and repositories are sent, never screen
/// contents). `--offline` keeps it local either way. A move changes only which session a pane is in;
/// every process keeps running. `--undo` reverses the last run.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent CLI flag per bool, as the verb declares them"
)]
#[derive(Debug, Args)]
#[usage(
    example = "phux organize --dry-run",
    example = "phux organize --offline work",
    example = "phux organize --undo"
)]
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
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}
