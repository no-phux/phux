//! The MCP tool table: one row per tool naming the CLI verb it mirrors (or
//! why it has none), how it executes, and what it does to the server.
//!
//! The adapter's annotations, its CLI residue gate and `phux`'s
//! `docs/reference/parity.md` read it.

mod cli_only;
mod hints;

pub use {
    cli_only::CLI_ONLY,
    hints::{Hints, UNMAPPED, hints, hints_for},
};

/// Which CLI verb a tool mirrors, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// The `phux` invocation path the tool mirrors (`ls`, `agent wait`).
    Cli(&'static str),
    /// No CLI verb: the tool exists only for automation, for this reason.
    AutomationOnly(&'static str),
}

/// How the adapter executes a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exec {
    /// In-process over `phux-client` (or another library): no subprocess,
    /// and the result is built by the function the CLI verb itself calls.
    InProcess,
    /// The residue: the adapter runs the canonical CLI with argv, for this
    /// reason. `CliAdapter` refuses any tool not marked this way.
    Cli(&'static str),
}

/// What one tool does, at the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touches {
    /// Looks at what the server has.
    Reads,
    /// Changes what the server keeps, and nothing that runs.
    Writes,
    /// Types into something that runs, or takes back what it started itself.
    /// The call is the consent.
    Acts,
    /// Ends something, cuts others off, or lets go of what is held: it is
    /// asked to `confirm`.
    Ends,
    /// Runs a local program (a plugin action): arbitrary effects.
    LocalExec,
    /// Reads local configuration only.
    LocalRead,
    /// Writes this host's work store (mail, claims): no server state, no
    /// PTY, nothing ended.
    LocalWrite,
}

impl Touches {
    /// Whether the tool asks the server for something.
    #[must_use]
    pub const fn asks_server(self) -> bool {
        matches!(self, Self::Reads | Self::Writes | Self::Acts | Self::Ends)
    }
}

/// One tool.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    /// The MCP tool name.
    pub name: &'static str,
    /// The CLI verb it mirrors.
    pub surface: Surface,
    /// How it executes.
    pub exec: Exec,
    /// What it does; the source of its annotations.
    pub touches: Touches,
}

/// Why the `AgentSession` verbs stay on the CLI.
const AGENT_SESSION: &str = "the Terminal-to-AgentSession resolution and the result documents \
     are assembled in the CLI command (`commands/agent/resource_session.rs`)";

const fn cli(name: &'static str, verb: &'static str, touches: Touches) -> Row {
    Row {
        name,
        surface: Surface::Cli(verb),
        exec: Exec::InProcess,
        touches,
    }
}

const fn residue(
    name: &'static str,
    verb: &'static str,
    why: &'static str,
    touches: Touches,
) -> Row {
    Row {
        name,
        surface: Surface::Cli(verb),
        exec: Exec::Cli(why),
        touches,
    }
}

/// Why the tools of `phux share` run it.
const IS_ITS_VERB: &str = "the server's share answers the verb, which prints the document";

/// Every tool in the catalog.
pub const TOOLS: &[Row] = &[
    Row {
        name: "phux_operation_status",
        surface: Surface::AutomationOnly(
            "observe an adapter-scoped mutation without blocking on approval",
        ),
        exec: Exec::InProcess,
        touches: Touches::LocalRead,
    },
    cli("phux_ls", "ls", Touches::Reads),
    cli("phux_upload", "upload", Touches::Acts),
    cli("phux_git", "git", Touches::Acts),
    cli("phux_snapshot", "snapshot", Touches::Reads),
    cli("phux_send_keys", "send-keys", Touches::Acts),
    cli("phux_paste", "paste", Touches::Acts),
    residue(
        "phux_run",
        "run",
        "the sentinel bracketing, the child's mirrored exit code, and the run deadline are the \
         CLI command's, and a failing command must still return its RunResult",
        Touches::Acts,
    ),
    cli("phux_wait", "wait", Touches::Reads),
    residue(
        "phux_new",
        "new",
        "`phux new` auto-starts a local server when none is listening, which runs the phux \
         binary; `phux_client::session` has the create, but not that server lifecycle",
        Touches::Writes,
    ),
    cli("phux_kill", "kill", Touches::Ends),
    cli("phux_rm", "rm", Touches::Ends),
    cli("phux_relaunch", "relaunch", Touches::Writes),
    cli("phux_detach", "detach", Touches::Ends),
    cli("phux_watch", "watch", Touches::Reads),
    cli("phux_ask", "ask", Touches::Writes),
    residue(
        "phux_launch",
        "launch",
        "integration resolution (enabled plugins, manifests, argv templates, native-session \
         restore) lives in the CLI command",
        Touches::Acts,
    ),
    cli("phux_spawn", "spawn", Touches::Writes),
    cli("phux_signal", "signal", Touches::Ends),
    cli("phux_tag", "tag", Touches::Writes),
    cli("phux_rename", "rename", Touches::Writes),
    cli("phux_insert_pane", "insert-pane", Touches::Writes),
    cli("phux_move_pane", "mv", Touches::Writes),
    cli("phux_swap_pane", "swap-pane", Touches::Writes),
    residue(
        "phux_archive",
        "archive",
        "the archive capture, its agent-session bridge, and the import live in the CLI command",
        Touches::Writes,
    ),
    cli("phux_plugin_action", "config run", Touches::LocalExec),
    Row {
        name: "phux_plugin_profile",
        surface: Surface::AutomationOnly(
            "lists the profiles configured plugin manifests declare; `phux plugin list` and \
             `phux config plugins` list the manifests, not their profiles",
        ),
        exec: Exec::InProcess,
        touches: Touches::LocalRead,
    },
    cli("phux_agent_list", "agent list", Touches::Reads),
    cli("phux_agent_show", "agent show", Touches::Reads),
    cli("phux_agent_explain", "agent explain", Touches::Reads),
    cli("phux_agent_questions", "agent questions", Touches::Reads),
    cli("phux_agent_set", "agent set", Touches::Writes),
    cli("phux_agent_clear", "agent clear", Touches::Writes),
    residue(
        "phux_agent_wait",
        "agent wait",
        "the transition wait, its exit-124 timeout document, and the result document are \
         assembled in the CLI command (`commands/agent/wait.rs`)",
        Touches::Reads,
    ),
    residue(
        "phux_agent_send_keys",
        "agent send-keys",
        "key-spec validation, the occupant check, operation-id minting, and the \
         error-code table live in the CLI command",
        Touches::Acts,
    ),
    residue(
        "phux_agent_prompt",
        "agent prompt",
        "operation-id minting, the fused wait's result document, and the error-code \
         table live in the CLI command",
        Touches::Acts,
    ),
    residue(
        "phux_agent_answer",
        "agent answer",
        "live-ask correlation and suggestion validation live in the CLI command",
        Touches::Acts,
    ),
    residue(
        "phux_agent_start",
        "agent start",
        "integration resolution and the detector readiness wait live in the CLI command",
        Touches::Acts,
    ),
    residue(
        "phux_agent_session_open",
        "agent session open",
        AGENT_SESSION,
        Touches::Writes,
    ),
    residue(
        "phux_agent_session_close",
        "agent session close",
        AGENT_SESSION,
        Touches::Acts,
    ),
    residue(
        "phux_agent_emit",
        "agent emit",
        AGENT_SESSION,
        Touches::Acts,
    ),
    residue(
        "phux_agent_log",
        "agent log",
        AGENT_SESSION,
        Touches::Writes,
    ),
    cli("phux_mail_send", "mail send", Touches::LocalWrite),
    residue("phux_share_ls", "share ls", IS_ITS_VERB, Touches::Reads),
    residue("phux_share_read", "share read", IS_ITS_VERB, Touches::Reads),
    residue(
        "phux_share_write",
        "share write",
        IS_ITS_VERB,
        Touches::Acts,
    ),
    residue("phux_share_edit", "share edit", IS_ITS_VERB, Touches::Acts),
    residue("phux_share_grep", "share grep", IS_ITS_VERB, Touches::Reads),
    residue(
        "phux_share_changes",
        "share changes",
        IS_ITS_VERB,
        Touches::Reads,
    ),
    residue("phux_share_rm", "share rm", IS_ITS_VERB, Touches::Acts),
    cli("phux_mail_read", "mail read", Touches::LocalWrite),
    cli("phux_mail_ack", "mail ack", Touches::LocalWrite),
    cli("phux_claim_take", "claim take", Touches::LocalWrite),
    cli("phux_claim_renew", "claim renew", Touches::LocalWrite),
    cli("phux_claim_release", "claim release", Touches::LocalWrite),
    cli("phux_claim_list", "claim list", Touches::LocalRead),
    residue(
        "phux_status",
        "status",
        "the status document (peer-credential pid, service state, log paths) is assembled by \
         the CLI command",
        Touches::Reads,
    ),
    residue(
        "phux_doctor",
        "doctor",
        "the health checks are the CLI's; a second copy could disagree with `phux doctor`",
        Touches::Reads,
    ),
    cli("phux_whoami", "whoami", Touches::Reads),
    cli("phux_resource_show", "resource show", Touches::Reads),
    cli("phux_resource_wait", "resource wait", Touches::Reads),
    cli("phux_resource_methods", "resource methods", Touches::Reads),
    Row {
        name: "phux_documents",
        surface: Surface::AutomationOnly(
            "the document-kind subset of `phux ls --json`'s `resources`, with each one's name",
        ),
        exec: Exec::InProcess,
        touches: Touches::Reads,
    },
    cli("phux_tree_snapshot", "agent tree snapshot", Touches::Writes),
    cli("phux_tree_wait", "agent tree follow", Touches::Writes),
    cli(
        "phux_surface_snapshot",
        "agent surface snapshot",
        Touches::Writes,
    ),
    cli(
        "phux_document_navigate",
        "agent page navigate",
        Touches::Acts,
    ),
    cli("phux_document_click", "agent page click", Touches::Acts),
    cli("phux_document_type", "agent page type", Touches::Acts),
    cli("phux_document_key", "agent page key", Touches::Acts),
    cli("phux_document_scroll", "agent page scroll", Touches::Acts),
    cli("phux_click_element", "agent tree click", Touches::Acts),
    cli("phux_app_open", "spawn", Touches::Acts),
    cli("phux_app_close", "kill", Touches::Ends),
    cli("phux_approvals", "approvals", Touches::Reads),
    cli("phux_approve", "approve", Touches::Ends),
];

/// The row for `tool`.
#[must_use]
pub fn row(tool: &str) -> Option<&'static Row> {
    TOOLS.iter().find(|row| row.name == tool)
}
