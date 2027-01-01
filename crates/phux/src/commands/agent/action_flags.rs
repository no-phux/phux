//! Flag groups flattened into [`super::action::AgentAction`] variants.
//! Each struct owns exactly its verb's flags.

use std::path::PathBuf;

/// `phux agent explain` options, including offline manifest inputs.
#[derive(Debug, usage::Args)]
pub(crate) struct ExplainFlags {
    /// Target selector (resolves to one pane). `.` or none: the
    /// pane this runs in, else the focused pane. Not used in offline (`--file`) mode.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) target: Option<String>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
    /// Evaluate a captured screen offline instead of querying the
    /// server. `-` reads stdin.
    #[usage(long, value_name = "PATH", conflicts("target"))]
    pub(crate) file: Option<PathBuf>,
    /// Agent kind whose manifest to evaluate, or one of its binary
    /// aliases. Required with `--file`: offline there is no foreground
    /// process group to identify the agent from.
    #[usage(long, value_name = "KIND", requires("--file"))]
    pub(crate) kind: Option<String>,
    /// OSC 0/2 title to evaluate `title`-scoped rules against. Overrides
    /// a JSON capture's own title; defaults to it, else to empty.
    #[usage(long, value_name = "TEXT", requires("--file"))]
    pub(crate) title: Option<String>,
    /// How to read `--file`. `auto` picks JSON when the first
    /// non-whitespace byte is `{`.
    #[usage(long, choices("auto", "json", "text"), requires("--file"))]
    pub(crate) format: Option<String>,
}

/// `phux agent list` filters, combined with AND.
#[derive(Debug, Default, usage::Args)]
pub(crate) struct ListFlags {
    /// Lifecycle state to include; repeat to OR several. Omit for all states.
    #[usage(
        long,
        value_name = "STATE",
        choices("unknown", "idle", "working", "blocked", "done")
    )]
    pub(crate) state: Vec<String>,
    /// Case-insensitive words matched across pane, session, agent, title and cwd.
    /// Every word must match; terminal contents are not searched.
    #[usage(long, value_name = "TEXT")]
    pub(crate) query: Option<String>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent native-command` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct NativeCommandFlags {
    /// Exact native activation from the session's structured view.
    #[usage(long)]
    pub(crate) activation: String,
    /// Nonzero command identity; retain it when querying an uncertain result.
    #[usage(long)]
    pub(crate) operation_id: u64,
    /// `NativeIntent` JSON: prompt, interrupt or answer with exact IDs.
    #[usage(long)]
    pub(crate) intent: String,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent set` flags: one per agent record field.
#[derive(Debug, usage::Args)]
pub(crate) struct SetFlags {
    /// Human-facing agent name (required, non-empty).
    #[usage(long)]
    pub(crate) name: String,
    /// Open-vocabulary kind slug, e.g. "claude" or "codex". Omitted, the
    /// pane keeps its current kind.
    #[usage(long)]
    pub(crate) kind: Option<String>,
    /// Declared lifecycle state.
    #[usage(long, choices("unknown", "idle", "working", "blocked", "done"))]
    pub(crate) state: Option<String>,
    /// Declared attention priority (defaults derive from state).
    #[usage(long, choices("none", "low", "normal", "high"))]
    pub(crate) attention: Option<String>,
    /// Free-form association label (fleet/job name).
    #[usage(long)]
    pub(crate) session: Option<String>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent prompt` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct PromptFlags {
    /// Require the pane's declared agent name to be this one.
    #[usage(long, value_name = "NAME")]
    pub(crate) expect_agent: Option<String>,
    /// Require the pane's declared agent kind slug to be this one.
    #[usage(long, value_name = "KIND")]
    pub(crate) expect_kind: Option<String>,
    /// After delivering, block until the agent transitions into a
    /// lifecycle state.
    #[usage(long)]
    pub(crate) wait: bool,
    /// Lifecycle state to wait for; repeat to OR several. Defaults to
    /// `idle`, `blocked`, `done`. Requires `--wait`.
    #[usage(
        long,
        value_name = "STATE",
        choices("idle", "working", "blocked", "done")
    )]
    pub(crate) until: Vec<String>,
    /// Give up waiting after this long and exit 124. A bare number is
    /// seconds. The prompt was still delivered. Requires `--wait` or
    /// `--when-quiet`; with `--when-quiet` it also caps the hold for a quiet
    /// pane (default 60s), and running out of that sends nothing.
    #[usage(long, value_name = "DURATION")]
    pub(crate) timeout: Option<crate::commands::duration::DurationArg>,
    /// Hold the prompt until no attached client has typed into the pane for
    /// this long and no typed line is left unsubmitted, then send it whole.
    /// A bare number is seconds. Use it when a person may be typing in the
    /// pane.
    #[usage(long, value_name = "DURATION")]
    pub(crate) when_quiet: Option<crate::commands::duration::DurationArg>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent send-keys` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct SendKeysFlags {
    /// Require the pane's declared agent name to be this one.
    #[usage(long, value_name = "NAME")]
    pub(crate) expect_agent: Option<String>,
    /// Require the pane's declared agent kind slug to be this one.
    #[usage(long, value_name = "KIND")]
    pub(crate) expect_kind: Option<String>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent answer` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct AnswerFlags {
    /// The id of the ask being answered, as carried by the `asked`
    /// event. Required: answering "whatever is being asked right now" is
    /// a level read, and a level read cannot tell one question from the
    /// next.
    #[usage(long, value_name = "ID")]
    pub(crate) id: String,
    /// The revision of the question that was read, as
    /// `phux agent questions` prints it. If the question has changed since,
    /// nothing is sent, and the error says what is asked now. Without it the
    /// answer goes to the question as it stands.
    #[usage(long, value_name = "N")]
    pub(crate) revision: Option<u64>,
    /// Send the Nth published suggestion, 1-based, verbatim.
    #[usage(long, value_name = "N", conflicts("--text"))]
    pub(crate) choice: Option<usize>,
    /// Send exactly this text. Refused when the ask published a
    /// suggestion set and this is not in it (see `--allow-unlisted`).
    #[usage(long, value_name = "TEXT")]
    pub(crate) text: Option<String>,
    /// Permit a `--text` answer outside the ask's published suggestions.
    #[usage(long, requires("--text"))]
    pub(crate) allow_unlisted: bool,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent start` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct StartFlags {
    /// Detection-manifest kind the started agent must identify as
    /// (`claude`, `codex`, ...). `phux agent explain --file` lists the
    /// loaded roster.
    #[usage(long, value_name = "KIND")]
    pub(crate) kind: String,
    /// Existing pane to start into. Never created, split, or moved.
    #[usage(long, value_name = "TARGET", complete = crate::commands::completers::targets)]
    pub(crate) target: String,
    /// Launch integration id. Defaults to the unique enabled
    /// integration whose `[agent_identity] kind` matches `--kind`
    /// (so `--kind claude` resolves `claude-code`), else the kind
    /// slug itself; two claimants are refused by name.
    #[usage(long, value_name = "ID")]
    pub(crate) integration: Option<String>,
    /// Give up waiting for readiness after this long and exit 124. A bare
    /// number is seconds. The command was still typed.
    #[usage(long, value_name = "DURATION")]
    pub(crate) timeout: Option<crate::commands::duration::DurationArg>,
    /// Submit and return without claiming readiness (exit 0,
    /// `ready: false`).
    #[usage(long)]
    pub(crate) no_wait: bool,
    /// Skip the available-shell precondition. Types the launch command
    /// into the pane whatever is running there.
    #[usage(long)]
    pub(crate) force: bool,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent emit` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct EmitFlags {
    /// Record type, one of the closed `AgentEventsJsonlV1` set. A type
    /// outside it is refused as `record_invalid`, with nothing written.
    // An open string here so `EmitRecord::new` answers with the
    // machine-readable `record_invalid` document, not a usage error.
    #[usage(long = "type", value_name = "T")]
    pub(crate) event_type: String,
    /// Record payload: a JSON object inline, or `-` to read it from
    /// stdin. `{}` when omitted.
    #[usage(long, value_name = "JSON")]
    pub(crate) data: Option<String>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent log` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct LogFlags {
    /// Keep streaming live records after the retained ones.
    #[usage(long)]
    pub(crate) follow: bool,
    /// Return only the last N retained records.
    #[usage(long, value_name = "N")]
    pub(crate) tail: Option<usize>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent usage` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct UsageFlags {
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
    /// Write the snapshot to the server's `phux.usage/v1` key.
    #[usage(long)]
    pub(crate) publish: bool,
    /// Ask every vendor now instead of reusing a reading under two
    /// minutes old (a rate-limit backoff still applies).
    #[usage(long)]
    pub(crate) refresh: bool,
}

/// `phux agent wait`'s flags.
#[derive(Debug, usage::Args)]
pub(crate) struct WaitFlags {
    /// Wait for the first matching transition from any local agent in
    /// the fleet instead of resolving one pane.
    #[usage(long)]
    pub(crate) any: bool,
    /// Lifecycle state to wait for; repeat to OR several. Defaults to
    /// `idle`, `blocked`, `done` — the three ways a turn ends.
    /// `unknown` is not spellable: it is departure, not a state.
    #[usage(
        long,
        value_name = "STATE",
        choices("idle", "working", "blocked", "done")
    )]
    pub(crate) until: Vec<String>,
    /// Give up after this long and exit 124. A bare number is seconds.
    /// Unbounded when omitted, matching `phux wait` — always pass one in a
    /// script.
    #[usage(long, value_name = "DURATION")]
    pub(crate) timeout: Option<crate::commands::duration::DurationArg>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent install-claude` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct InstallClaudeFlags {
    /// Shell rc file to activate (auto-detected from SHELL).
    #[usage(long, choices("zsh", "bash", "fish"))]
    pub(crate) shell: Option<String>,
    /// Absolute path to the real Claude executable (auto-detected from PATH).
    #[usage(long, value_name = "PATH")]
    pub(crate) real: Option<std::path::PathBuf>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent install-shim` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct InstallShimFlags {
    /// Only this agent (repeatable).
    #[usage(long, value_enum, value_name = "AGENT")]
    pub(crate) agent: Vec<crate::skill::setup::SkillAgent>,
    /// Every agent installed on this machine; one not on `PATH` is
    /// skipped.
    #[usage(long)]
    pub(crate) all: bool,
    /// Shell rc file to activate (auto-detected from SHELL).
    #[usage(long, choices("zsh", "bash", "fish"))]
    pub(crate) shell: Option<String>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}

/// `phux agent uninstall-shim` flags.
#[derive(Debug, usage::Args)]
pub(crate) struct UninstallShimFlags {
    /// Only this agent (repeatable). Default: all of them.
    #[usage(long, value_enum, value_name = "AGENT")]
    pub(crate) agent: Vec<crate::skill::setup::SkillAgent>,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
}
