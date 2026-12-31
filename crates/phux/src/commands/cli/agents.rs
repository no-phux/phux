//! The `Agents` verbs.

use crate::commands::{JsonOpt, NoteLevelArg, NotifyModeArg, SignalArg, SpawnSplit, agent, coord};
use usage::Args;

/// Start an agent integration in a new pane
///
/// Resolves INTEGRATION (a `phux launch --list` id) to the `[launch]`
/// command of an enabled plugin's integration template and creates a pane
/// running it, with its agent name and kind set. Extra agent arguments
/// follow `--`: `phux launch codex -- --model o3`.
#[derive(Debug, Args)]
#[usage(
    example = "phux launch --list",
    example = "phux launch codex -- --model o3",
    example = "phux launch --target @7 --split vertical codex"
)]
pub(crate) struct LaunchArgs {
    /// Integration id to launch (from `phux launch --list`).
    #[usage(value_name = "INTEGRATION")]
    pub(crate) integration: Option<String>,

    /// List launchable integrations from enabled plugins and exit.
    #[usage(long)]
    pub(crate) list: bool,

    /// Resolve and print the launch argv (and cwd) without spawning a pane.
    #[usage(long, alias = "dry-run")]
    pub(crate) print: bool,

    /// Use the integration's declared ACP agent, never terminal input.
    #[usage(long)]
    pub(crate) acp: bool,

    /// Existing session that owns a native agent and its guardian.
    #[usage(long, value_name = "SESSION", complete = crate::commands::completers::sessions)]
    pub(crate) session: Option<String>,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    /// Existing local pane beside which to place the launched pane.
    #[usage(long, value_name = "TARGET", complete = crate::commands::completers::targets, conflicts("--list", "--print", "--acp"))]
    pub(crate) target: Option<String>,

    /// Placement axis: `horizontal` stacks the panes, `vertical`
    /// places them side-by-side (requires `--target`).
    #[usage(long, value_enum, default = "horizontal", requires("--target"))]
    pub(crate) split: SpawnSplit,

    /// Fraction of the split retained by TARGET (requires `--target`).
    #[usage(
        long,
        default = "0.5",
        default_value_t = 0.5,
        requires("--target"),
        validate = "float(value) > 0 && float(value) < 1",
        validate_error = "ratio must be finite and strictly between 0 and 1"
    )]
    pub(crate) ratio: f32,

    /// Working directory for a `working_directory = "workspace"`
    /// template. Defaults to the current directory.
    #[usage(short = 'c', long = "cwd", value_name = "DIR")]
    pub(crate) cwd: Option<std::path::PathBuf>,

    /// Extra arguments appended to the agent command, after `--`.
    #[usage(double_dash = "required")]
    pub(crate) extra: Vec<String>,
}

/// Take exclusive input control of a pane for a while
///
/// While held, only your input reaches the pane: every connection of the
/// principal you act as (on the owner socket, every local client) may type,
/// and everyone else's keystrokes and `send-keys` are locked out. The lease
/// outlives this command and holds until `--ttl` passes or `phux give`. To
/// hold it only while attached, use `phux attach --take` or the `take-input`
/// key.
#[derive(Debug, Args)]
#[usage(
    example = "phux take --ttl 10m @7",
    example = "phux take --ttl 300 @7",
    after_help = "See also: `phux give` hands control back, and `phux claim` reserves file paths rather than a pane."
)]
pub(crate) struct TakeArgs {
    /// Target selector (resolves to one pane).
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    /// How long to hold the lease before the server releases it. A bare
    /// number is seconds; 1s to 4294967s.
    #[usage(long, value_name = "DURATION")]
    pub(crate) ttl: crate::commands::duration::DurationArg<
        crate::commands::duration::Secs,
        1000,
        4_294_967_000,
    >,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Give back input control taken with `take`
///
/// Releases a lease you took with `phux take`. Someone else's lease (another
/// principal's, or a `phux attach --take`) is refused, not released: release
/// that with its `give-input` key or by detaching. A no-op if nobody holds
/// the pane. TARGET is a selector.
#[derive(Debug, Args)]
#[usage(
    example = "phux give @7",
    example = "phux give --json @7",
    after_help = "See also: `phux take` takes control, and `phux claim` reserves file paths rather than a pane."
)]
pub(crate) struct GiveArgs {
    /// Target selector (resolves to one pane).
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Post a note for a pane.
#[derive(Debug, Args)]
#[usage(
    about = "Post a note for a pane, shown as a toast",
    long_about = "Post a note for a pane, shown as a toast\n\n\
            The desktop app and the TUI show the note as a toast; a `warn` or `error` note \
            for a pane out of sight also raises a system notification. Each \
            note replaces the pane's last one. The pane keeps its last five \
            notes for `phux resource show`, where a note replaces the one with \
            its `--id`. Inside a pane the note is about that pane; elsewhere, \
            the focused pane.",
    example = "phux notify \"formatted 3 files\"",
    example = "phux notify --level error \"build failed\" \"3 errors in src/lib.rs\"",
    example = "phux notify --id deploy \"deploy 90%\""
)]
pub(crate) struct NotifyArgs {
    /// What the note says, on one line.
    pub(crate) title: String,

    /// More detail, shown under the title.
    pub(crate) body: Option<String>,

    /// How much it matters.
    #[usage(long, value_enum, default = "info")]
    pub(crate) level: NoteLevelArg,

    /// The pane the note is about (a selector). Default: this pane.
    #[usage(long, value_name = "TARGET", complete = crate::commands::completers::targets)]
    pub(crate) pane: Option<String>,

    /// Name the note, so a later note with this id replaces it in the
    /// pane's history.
    #[usage(long, value_name = "ID")]
    pub(crate) id: Option<String>,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Mute or unmute a pane's notifications.
#[derive(Debug, Args)]
#[usage(
    about = "Mute or unmute a pane's notifications",
    long_about = "Mute or unmute a pane's notifications\n\n\
            `unread-only` keeps the pane's marks and counts but raises no toast, \
            sound or system notification, and tells no phone that is away. \
            `off` also leaves it out of counts. \
            `on` restores notifications. It is for every client and stays over \
            restarts; `phux ls` shows it. A session, tab or tag target sets every \
            pane it holds now, and a session also those made in it later \
            (`phux spawn --notify` says otherwise for one). An approval that \
            waits for you is always told; a question that the program asks in its \
            pane is muted with it.",
    example = "phux notify-mode @4 off",
    example = "phux notify-mode '#watchers' on"
)]
pub(crate) struct NotifyModeArgs {
    /// The pane, or the session, tab or tag whose panes to set.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    /// The mode.
    #[usage(value_enum)]
    pub(crate) mode: NotifyModeArg,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Mark a pane seen.
#[derive(Debug, Args)]
#[usage(
    about = "Mark a pane seen on every client",
    long_about = "Mark a pane seen on every client\n\n\
            Clears the pane's unseen mark. \
            The server marks a pane when it prints, rings its bell, or its \
            agent finishes while no client shows it; `unseen` in `phux ls \
            --json` counts those that finished or rang. A session, tab or \
            tag target clears every pane it holds now.",
    example = "phux seen @4",
    example = "phux seen work"
)]
pub(crate) struct SeenArgs {
    /// The pane, or the session, tab or tag whose panes to clear.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Mark a pane as unread.
#[derive(Debug, Args)]
#[usage(
    about = "Mark a pane as unread on every client",
    long_about = "Mark a pane as unread on every client\n\n\
            Gives the pane the unseen mark of new output, to come back to it \
            later. It alerts nobody, and is not in the `unseen` count of `phux \
            ls --json`. The next look at the pane clears it, or `phux seen`. A \
            session, tab or tag target marks every pane it holds now.",
    example = "phux unseen @4",
    example = "phux unseen '#review'"
)]
pub(crate) struct UnseenArgs {
    /// The pane, or the session, tab or tag whose panes to mark.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Signal a pane's process group.
#[derive(Debug, Args)]
#[usage(
    about = "Send a signal to a pane's process group",
    long_about = "Send a signal to a pane's process group\n\n\
            Delivers a POSIX signal to the program in the resolved pane and \
            every subprocess it spawned; `phux kill` destroys the pane instead. \
            `freeze` (SIGSTOP) pauses the process and `resume` (SIGCONT) lets \
            it run again.",
    example = "phux signal build freeze",
    example = "phux signal --yes . interrupt"
)]
pub(crate) struct SignalArgs {
    /// Target selector (resolves to one pane).
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    /// Which signal to deliver.
    #[usage(value_enum)]
    pub(crate) signal: SignalArg,

    /// Make the signal safe to retry: a repeat with the same key (32 hex
    /// digits) answers the first signal's result and delivers nothing.
    /// Needs a server new enough to keep the key.
    #[usage(long = "idempotency-key", value_name = "HEX32")]
    pub(crate) idempotency_key: Option<String>,
    /// Deliver `interrupt`, `terminate`, or `kill` without asking. Without
    /// it those three ask on a terminal and refuse with exit 2 when stdin
    /// is not one.
    #[usage(long)]
    pub(crate) yes: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Send, read, and acknowledge mail between agents
///
/// Mail lives in this host's work store and survives restarts; on a host
/// joined to a hub, in the hub's. An agent is addressed by its pane
/// (`@749`, `pi@749`, `hub/@749`); anything outside a pane uses a name.
/// `send` stores mail. Without an inbox integration, the recipient must
/// read it explicitly. Reply in the same thread to confirm receipt.
/// You speak as `--as`, else `$PHUX_AGENT_ADDRESS`, else the pane you run
/// in (`phux whoami` shows it), else `$USER`.
///
/// Exit status: 0 success; 1 the message is unknown or the store failed;
/// 2 the command line was refused.
#[derive(Debug, Args)]
#[usage(
    example = "phux mail send @749 -t login -m \"tests pass on main\"",
    example = "phux mail read --peek",
    example = "phux mail wait --json"
)]
pub(crate) struct MailArgs {
    #[usage(subcommand)]
    pub(crate) action: coord::MailAction,
}

/// Claim paths so other agents leave them alone
///
/// A claim covers its path and everything under it and lapses at its
/// deadline. Every acquisition receives one fence; `renew FENCE` and
/// `release FENCE` require it. Exclusive claims conflict on overlapping
/// paths; shared holders coexist. Claims are advisory: nothing stops a
/// write.
///
/// Exit status: 0 success; 1 a live acquisition conflicts or the store
/// failed; 2 the command line was refused.
#[derive(Debug, Args)]
#[usage(
    example = "phux claim take src/auth --note \"rewriting login\"",
    example = "phux claim list",
    example = "phux claim release 42",
    after_help = "See also: `phux take` and `phux give` control who types into a pane."
)]
pub(crate) struct ClaimArgs {
    #[usage(subcommand)]
    pub(crate) action: coord::ClaimAction,
}

/// List actions held for approval
///
/// A workload whose grant holds `?signal`, `?terminate`, or `?input` has
/// those actions held by the server until someone holding the same verbs
/// un-held approves or denies them. Lists each waiting action's id, asker,
/// action in words ("Close pane @4"), and time left.
#[derive(Debug, Args)]
#[usage(example = "phux approvals", example = "phux approvals --json")]
pub(crate) struct ApprovalsArgs {
    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Approve a held action
///
/// The server runs the held action once as the workload that asked. Asks
/// on a terminal; pass `--yes` when stdin is not one. Credential requests
/// need interactive review and `--yes` cannot approve them.
#[derive(Debug, Args)]
#[usage(example = "phux approve 7", example = "phux approve --yes 7")]
pub(crate) struct ApproveArgs {
    /// The approval id `phux approvals` lists.
    pub(crate) id: String,

    /// Approve a noncredential held action without asking.
    #[usage(long)]
    pub(crate) yes: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Deny a held action
///
/// Refuses the held action ID: the workload that asked gets a
/// permission-denied answer and nothing runs.
#[derive(Debug, Args)]
#[usage(example = "phux deny 7", example = "phux deny --json 7")]
pub(crate) struct DenyArgs {
    /// The approval id `phux approvals` lists.
    pub(crate) id: String,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Report that an agent in a pane is waiting on a human answer.
#[derive(Debug, Args)]
#[usage(
    about = "Report that an agent is waiting on a human",
    long_about = "Report that an agent is waiting on a human\n\n\
            Emits the same `asked` event as the `phux-ask` title sentinel \
            without writing escape sequences into the pane. The command \
            neither attaches nor resizes the pane.\n\n\
            On a 2.0 server the answer is never typed into the pane: \
            `--wait` waits for it and prints it on stdout, and without it \
            the answer is kept for `phux ask --result ID TARGET`. A question \
            that was taken back exits 1, and `--timeout` running out 124; the \
            question stays open then. A restart of the server drops the question \
            and its answer, and `--result` says so; an upgrade keeps both. With `--for-program` it is told, and \
            answered only in the pane, where the agent shows its dialog.",
    example = "phux ask --wait --suggest yes --suggest no . \"Deploy?\"",
    example = "phux ask @7 --id deploy --suggest Yes --suggest No \"Deploy?\"",
    example = "phux ask @3 --json \"Need approval\"",
    example = "phux ask @3 --surface @7 --suggest Done \"Sign in to GitHub on this screen\""
)]
pub(crate) struct AskArgs {
    /// Target selector: session, session:tab, session:tab.pane,
    /// @id, or `.`: the pane this runs in, else the focused pane. `=` is
    /// unsupported by headless commands.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: String,

    /// Stable question id for answer correlation. Default: a fresh
    /// `ask-<pid>`, printed on success.
    #[usage(long)]
    pub(crate) id: Option<String>,

    /// Suggested answer. Repeat to preserve display order.
    #[usage(long = "suggest", value_name = "TEXT")]
    pub(crate) suggestions: Vec<String>,

    /// How long the agent has already been waiting. A bare number is
    /// seconds.
    #[usage(long, value_name = "DURATION")]
    pub(crate) elapsed_seconds: Option<crate::commands::duration::DurationArg>,

    /// A screen the person opens to answer: a document resource such as a
    /// `pixel_surface`, by id (`@7`). Clients offer to open it.
    #[usage(long, value_name = "ID")]
    pub(crate) surface: Option<String>,

    /// Wait for the answer and print it. Ctrl-C takes the question back.
    #[usage(long)]
    pub(crate) wait: bool,

    /// How long to wait at most. A bare number is seconds.
    #[usage(long, value_name = "DURATION", requires("--wait"))]
    pub(crate) timeout: Option<crate::commands::duration::DurationArg>,

    /// Print the answer to the last question of this id, and ask nothing.
    /// With `--wait`, wait for it.
    #[usage(
        long,
        value_name = "ID",
        conflicts("--id", "--suggest", "--elapsed-seconds", "--surface", "--for-program")
    )]
    pub(crate) result: Option<String>,

    /// The agent in the pane shows a dialog of its own, which is answered there
    /// and nowhere else. For hooks.
    #[usage(long, conflicts("--wait", "--suggest"))]
    pub(crate) for_program: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    /// Human-facing question text. Required unless `--result` is given.
    pub(crate) question: Option<String>,
}

/// Offer a list in the attached client and print the choice.
#[derive(Debug, Args)]
#[usage(
    about = "Offer a list in the attached client and print the choice",
    long_about = "Offer a list in the attached client and print the choice\n\n\
            Items are the arguments, else stdin's lines. The list is drawn on \
            this terminal. Inside a phux pane the items are also open as a \
            question (at most 16 items), which a client or `phux agent answer` \
            can answer. The terminal client shows it in the pane with the \
            keyboard as a list that filters as you type, if all items are in it. \
            With `--multi` type several numbers, or tick rows with Tab in the \
            client's list; they are printed one a line, in the order of the items. \
            The choice is printed on stdout with exit 0; Escape, Ctrl-C or \
            Ctrl-D cancel with exit 1; with no terminal it exits 2.",
    example = "phux pick mini macbook powerhouse-1",
    example = "git branch --format='%(refname:short)' | phux pick --prompt Branch",
    example = "phux pick --multi mini macbook powerhouse-1"
)]
pub(crate) struct PickArgs {
    /// The question shown above the list.
    #[usage(long, default = "Pick one", value_name = "TEXT")]
    pub(crate) prompt: String,

    /// Let more than one be chosen.
    #[usage(long = "multi")]
    pub(crate) many: bool,

    /// Items to choose from. Omit to read one per line from stdin.
    #[usage(trailing_var_arg)]
    pub(crate) items: Vec<String>,
}

/// See and drive the agents running in panes
///
/// Inference (`list`/`show`/`explain`) reports the agent phux infers is
/// running in each pane. `set`/`clear` write and delete an explicit
/// per-pane agent identity that overrides inference.
#[derive(Debug, Args)]
#[usage(
    example = "phux agent list",
    example = "phux agent show @7",
    example = "phux agent prompt --wait @7 \"run the tests and fix failures\""
)]
pub(crate) struct AgentArgs {
    #[usage(subcommand)]
    pub(crate) action: agent::AgentAction,
}
