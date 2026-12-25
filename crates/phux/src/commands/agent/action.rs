//! The `phux agent` grammar: [`AgentAction`], one variant per verb. Long
//! flag sets live in [`super::action_flags`] so each file stays readable.

use super::action_flags::{
    AnswerFlags, EmitFlags, ExplainFlags, ListFlags, LogFlags, NativeCommandFlags, PromptFlags,
    SendKeysFlags, SetFlags, StartFlags, UsageFlags,
};
use super::resource_session;

#[derive(Debug, usage::Subcommands)]
pub(crate) enum AgentAction {
    /// Internal durable SDK guardian, bootstrapped by the native spawn transaction.
    #[usage(hide)]
    Host,
    /// Send a typed SDK intent to the exact `AgentSession` and activation
    ///
    /// This never pastes, sends keys, takes another viewer's lease, or
    /// assumes that a queued dialog response was consumed.
    NativeCommand {
        /// `AgentSession` resource @N, not the pane it belongs to.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        #[usage(flatten)]
        flags: NativeCommandFlags,
    },
    /// Read current questions from the server, without reading a title or transcript
    Questions {
        /// Exact local @N or AUTHORITY/^RESOURCE, not a focus selector.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
    },
    /// Respond to an exact structured question as a human; never types into a pane
    RespondQuestion {
        /// JSON with the returned question reference, decimal-string `operation_id` and response.
        #[usage(long)]
        request_json: String,
    },
    /// Read a previously submitted response receipt without resending
    QuestionReceipt {
        /// Original exact question reference as JSON.
        #[usage(long, value_name = "JSON")]
        question_json: String,
        /// Original nonzero decimal operation ID.
        #[usage(long, value_name = "ID")]
        operation_id: String,
    },
    /// List every pane's detected or declared agent and current state
    ///
    /// The third column is the pane's `%name` (`opencode`, `opencode-2`),
    /// `-` with no agent record, or the `phux agent set` that names the pane
    /// when `%` cannot reach its name. JSON carries `address` and
    /// `address_refusal`.
    #[usage(alias = "ls")]
    List {
        #[usage(flatten)]
        flags: ListFlags,
    },
    /// Show inferred state for one pane
    Show {
        /// Target selector (resolves to one pane). `.` or none: the
        /// pane this runs in, else the focused pane.
        #[usage(complete = crate::commands::completers::targets)]
        target: Option<String>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Explain the evidence behind one pane's state
    ///
    /// With `--file` this runs offline: it evaluates the compiled detection
    /// manifests against a captured screen (`phux snapshot --json` output
    /// or plain text, `-` for stdin) and prints the text every region
    /// resolved to. That is the mode for authoring a manifest. A text
    /// capture carries no title, so pass `--title` for title-scoped rules.
    Explain {
        #[usage(flatten)]
        flags: ExplainFlags,
    },
    /// Declare the agent identity and state associated with a pane
    ///
    /// Writes the whole agent record (last writer wins), keeping the pane's
    /// kind when `--kind` is omitted, then reads it back. Exits 1
    /// (`agent_record_unconfirmed`) when the read-back does not confirm it.
    Set {
        /// Target selector (resolves to one pane). `.` or none: the
        /// pane this runs in, else the focused pane.
        #[usage(complete = crate::commands::completers::targets)]
        target: Option<String>,
        #[usage(flatten)]
        flags: SetFlags,
    },
    /// Report hook-sourced lifecycle evidence to the pane's detector
    ReportState {
        /// Target selector (resolves to one pane).
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Lifecycle evidence from the integration hook.
        #[usage(choices("working", "blocked", "done"))]
        state: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Block until a pane's agent TRANSITIONS into a lifecycle state
    ///
    /// Satisfied only by an observed transition, never by a level read of
    /// the current state, because `idle` is also what a pane with no agent
    /// reads as. A pane already resting in a target state when the wait
    /// begins therefore times out (124); `phux agent show` is the level
    /// read. A record that goes away mid-wait ends it as a departure
    /// (exit 1).
    Wait {
        /// Target selector (resolves to one pane). Omit for the focused
        /// pane.
        #[usage(complete = crate::commands::completers::targets, conflicts("--any"))]
        target: Option<String>,
        #[usage(flatten)]
        flags: super::action_flags::WaitFlags,
    },
    /// Hand an agent a turn's worth of work, with a delivery receipt
    ///
    /// The prompt text and Enter ride one acknowledged, idempotent
    /// operation, so a caller that gets no answer can ask again without
    /// risking a duplicate turn. An older server or a pane on a linked
    /// machine is
    /// refused rather than downgraded. An OK means the bytes were queued,
    /// not consumed. If delivery comes back UNKNOWN, do not resend: read
    /// the pane.
    ///
    /// `--wait` then blocks until an observed transition, as `phux agent
    /// wait` does. Two concurrent prompts to the same pane collide, and the
    /// later one is refused as busy.
    Prompt {
        /// Target selector (resolves to one pane).
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// The prompt text. Single-line: a raw newline is refused.
        text: String,
        #[usage(flatten)]
        flags: PromptFlags,
    },
    /// Send keys to a pane, but only if it still hosts the expected agent
    ///
    /// Like top-level `phux send-keys`, but it re-checks the pane's declared
    /// agent identity immediately before writing and refuses if the
    /// occupant changed. Every key is validated before any byte is written,
    /// and the batch rides one acknowledged operation. For prose you want
    /// an agent to act on, use `phux agent prompt`.
    SendKeys {
        /// Target selector (resolves to one pane).
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Key specs: named keys (`Enter`, `C-c`, `M-x`, `Up`) or literal
        /// text. A literal run immediately before `Enter` is sent as one
        /// submission-safe paste.
        #[usage(required)]
        keys: Vec<String>,
        #[usage(flatten)]
        flags: SendKeysFlags,
    },
    /// Answer a pane's pending agent question by validated choice
    ///
    /// Replies with one of the suggestions the asking agent published in
    /// its `asked` event, unless you pass `--allow-unlisted`. `--id` is
    /// required and the pane must still be asking that exact question: a
    /// stale id or a pane that is not asking is refused with nothing
    /// written. The answer rides one acknowledged, idempotent input batch.
    Answer {
        /// Target selector (resolves to one pane).
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        #[usage(flatten)]
        flags: AnswerFlags,
    },
    /// Start an agent inside an existing shell pane, and return when it is
    /// ready for input
    ///
    /// The layout-free sibling of `phux launch`: it creates, splits, and
    /// moves nothing, and types the same launch command into the pane's
    /// shell as one acknowledged batch. Ready is the first detector
    /// publication after submit, not `state == idle`; `--json` reports
    /// which rule matched. A `--kind` with no detection manifest is refused
    /// up front.
    Start {
        /// Human-facing agent name to bind to the pane. Must match
        /// `^[a-z][a-z0-9_-]{0,31}$`.
        name: String,
        #[usage(flatten)]
        flags: StartFlags,
        /// Extra arguments appended to the integration's launch command.
        #[usage(trailing_var_arg, value_name = "ARGS")]
        args: Vec<String>,
    },
    /// Fork a pane's agent conversation into a new pane beside it
    ///
    /// Starts the integration's `fork_args` command with the pane's stored
    /// provider session id, in the pane's directory, and records the new
    /// pane as its child. The original keeps running untouched. An agent
    /// whose template declares no `fork_args`, or a pane with no stored
    /// session, is refused and no pane is created.
    Fork {
        /// Target selector (resolves to one pane).
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Split the original pane side-by-side (the default). A pane that
        /// is not in its session's shown layout forks into a new tab.
        #[usage(long, conflicts("--tab"))]
        split: bool,
        /// Open the fork in a new tab of the original's session.
        #[usage(long)]
        tab: bool,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Clear a pane's declared agent identity
    ///
    /// Deletes the agent record, then reads it back. Exits 1
    /// (`agent_record_unconfirmed`) when a record is still there or the
    /// server refused the read.
    Clear {
        /// Target selector (resolves to one pane). `.` or none: the
        /// pane this runs in, else the focused pane.
        #[usage(complete = crate::commands::completers::targets)]
        target: Option<String>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Open or close a pane's agent session (an `AgentSession` resource)
    ///
    /// An agent session is the server-side event log an agent harness
    /// appends to with `phux agent emit` and anyone reads with `phux agent
    /// log`. Closing the pane closes it; closing it never touches the pane.
    Session {
        #[usage(subcommand)]
        action: resource_session::SessionAction,
    },
    /// Read, follow, and mirror a pane's accessibility tree
    ///
    /// An accessibility tree is a pane's child resource that a producer
    /// feeds with whole documents of an application's accessibility tree;
    /// `snapshot` reads the newest and `follow --until TEXT` waits on it.
    /// Needs a server that advertises `ACCESSIBILITY_TREE`.
    Tree {
        #[usage(subcommand)]
        action: super::tree::TreeAction,
    },
    /// Read, follow, and mirror a pane's pixel surface
    ///
    /// A pixel surface is a pane's child resource that a producer feeds
    /// with PNG or JPEG images of a window or display; `snapshot` writes the newest
    /// and `follow` every one. Needs a server that advertises
    /// `PIXEL_SURFACE`.
    Surface {
        #[usage(subcommand)]
        action: super::tree::SurfaceAction,
    },
    /// Read, follow, and produce a pane's typed document
    ///
    /// A typed document is a pane's child resource that a producer feeds
    /// with whole documents of the content type it was opened with
    /// (Markdown, SVG, CSV, JSON, PNG...). Needs `TYPED_DOCUMENT`.
    Doc {
        #[usage(subcommand)]
        action: super::tree::DocAction,
    },
    /// Mirror and drive a browser page over the Chrome debugging protocol
    ///
    /// A browser page over the Chrome debugging protocol (CDP), as a tree (its
    /// accessibility tree) and a surface (its screencast) under one pane.
    /// Needs a browser started with `--remote-debugging-port`.
    Page {
        #[usage(subcommand)]
        action: super::tree::PageAction,
    },
    /// Launch an application and mirror it as resources
    ///
    /// An application as resources: launched, mirrored from its own pane,
    /// and quit with it. `phux spawn --app` is the short form.
    App {
        #[usage(subcommand)]
        action: super::tree::AppAction,
    },
    /// Give a command a private display that starts when a GUI app connects
    ///
    /// Linux only. GUI apps the command starts open on a headless sway of
    /// their own, mirrored from this pane, never on your screen.
    /// `phux spawn --display` is the short form.
    Display {
        #[usage(subcommand)]
        action: super::tree::DisplayAction,
    },
    /// Append one record to a pane's agent session
    ///
    /// The record is one `AgentEventsJsonlV1` line: `--type` from the closed
    /// set (`session_start`, `prompt`, `tool_start`, `tool_end`,
    /// `notification`, `ask`, `stop`, `session_end`, `state`, `provider_raw`)
    /// and `--data`, a JSON object. The server stamps `seq` and `ts_ms` and
    /// derives the agent's lifecycle state from the stream. Only a local
    /// connection may append; a remote peer is refused with `not_producer`.
    /// Prints nothing on success.
    Emit {
        /// The session: its resource id, the pane hosting it, or `%name`.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        #[usage(flatten)]
        flags: EmitFlags,
    },
    /// Read a pane's agent session stream
    ///
    /// The retained records arrive first and, with `--follow`, live records
    /// after them until Ctrl-C or the session closes. There is no
    /// `--timeout`. A follower that falls behind records the session has
    /// already evicted exits 1 rather than skip them.
    Log {
        /// The session: its resource id, the pane hosting it, or `%name`.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        #[usage(flatten)]
        flags: LogFlags,
    },
    /// Make plain `claude` launch inside phux and declare its identity
    InstallClaude {
        #[usage(flatten)]
        flags: super::action_flags::InstallClaudeFlags,
    },
    /// Remove the claude-in-phux shim and shell activation
    UninstallClaude {
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Make plain agent commands (`claude`, `codex`, `opencode`, `pi`)
    /// launch inside phux
    ///
    /// Claude gets the same hook-fed shim as `install-claude`. Codex,
    /// `OpenCode` and pi get a launch-only shim that declares the pane's
    /// agent identity. One-shot runs go straight to the real binary. Every
    /// shim lives in `~/.local/share/phux/shims`, activated by one shell rc
    /// block.
    InstallShim {
        #[usage(flatten)]
        flags: super::action_flags::InstallShimFlags,
    },
    /// Remove agent shims; the shell rc block goes with the last one
    UninstallShim {
        #[usage(flatten)]
        flags: super::action_flags::UninstallShimFlags,
    },
    /// Show the AI plan limits this host can see
    ///
    /// Reads each signed-in subscription's usage limits from the vendor's
    /// own credentials (Claude Code, Codex, Grok Build) and prints
    /// utilization and reset times per plan. Credentials are only read,
    /// never refreshed, and go only to the vendor that issued them;
    /// requests are spaced at least two minutes apart per vendor.
    ///
    /// `--publish` also writes the result to the server's `phux.usage/v1`
    /// Global metadata key; the usage plugin runs this from its hooks. Does
    /// not start a server.
    Usage {
        #[usage(flatten)]
        flags: UsageFlags,
    },
    /// Compatibility entry point for the agent-stats plugin.
    #[usage(hide)]
    Stats {
        /// Record the hook event and write the key.
        #[usage(long)]
        publish: bool,
    },
    /// Internal: read one Claude Code hook payload from stdin and print the
    /// fields the generated shim splices into its `phux` calls, as one line
    /// of shell-safe tokens. Hidden because it is the wrapper's JSON reader,
    /// not a promise that phux ships a JSON tool.
    #[usage(name = "hook-payload", hide)]
    HookPayload,
    /// Internal: read one Claude Code hook payload from stdin and print the
    /// `provider_raw` data of its `phux.transcript/v1` entry, or nothing.
    /// Called by the generated shim and the Claude and Grok plugins.
    #[usage(name = "hook-transcript", hide)]
    HookTranscript,
    /// Internal: read one Claude Code `Stop` payload from stdin and write
    /// TARGET's `phux.recap/v1`: the turn's last message and the changes in
    /// its git working directory. Hidden because only the hooks call it.
    #[usage(name = "hook-recap", hide)]
    HookRecap {
        /// The pane the turn ran in.
        target: String,
    },
}
