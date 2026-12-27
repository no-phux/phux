use std::path::Path;
use std::process::ExitCode;

use pair::PairAction;
use phux_client::attach::AttachError;
use phux_client::attach::connection::Connection;
use phux_protocol::wire::frame::{Command as WireCommand, CommandResult};

mod cli;
mod diagnostics;
mod targets;

pub(crate) use cli::*;
pub(crate) use diagnostics::{print_attach_error, report_no_server};
pub(crate) use targets::{
    agent_refusal, ambiguous_target, parse_selector, parse_target, report_agent_resolve_error,
    resolve_resource, resolve_target, resolve_target_for_input, resolve_targets,
    resolve_targets_for_input, resolve_terminal_target,
};

/// The verb-scoped `--remote` this command carries, if any.
pub(crate) fn verb_remote(command: &Command) -> Option<&str> {
    match command {
        Command::Attach(AttachArgs { remote, .. }) | Command::Api(ApiArgs { remote, .. }) => {
            remote.as_deref()
        }
        Command::Ls(LsArgs { remote, .. })
        | Command::Whoami(WhoamiArgs { remote, .. })
        | Command::Version(VersionArgs { remote, .. })
        | Command::New(NewArgs { remote, .. })
        | Command::Kill(KillArgs { remote, .. })
        | Command::Rename(RenameArgs { remote, .. })
        | Command::Lock(LockArgs { remote, .. })
        | Command::Unlock(UnlockArgs { remote, .. })
        | Command::Detach(DetachArgs { remote, .. })
        | Command::Upload(UploadArgs { remote, .. })
        | Command::Download(DownloadArgs { remote, .. })
        | Command::Cp(CpArgs { remote, .. })
        | Command::Credentials(CredentialsArgs {
            action: CredentialsAction::Serve { remote, .. } | CredentialsAction::Run { remote, .. },
        })
        | Command::Project(ProjectArgs {
            action: ProjectAction::Link { remote, .. } | ProjectAction::Unlink { remote, .. },
        }) => remote.remote.as_deref(),
        Command::Forward(args) => args.verb_remote(),
        _ => None,
    }
}

pub(crate) mod agent;
pub(crate) mod agent_pipe;
#[path = "../../../../plugins/agent-stats/native/mod.rs"]
pub(crate) mod agent_stats;
pub(crate) mod approvals;
pub(crate) mod archive;
pub(crate) mod ask;
pub(crate) mod attach;
pub(crate) mod attach_cli;
pub(crate) mod audit;
pub(crate) mod bootstrap;
pub(crate) mod channel;
pub(crate) mod chat;
pub(crate) mod clipboard;
pub(crate) mod completers;
pub(crate) mod completion;
pub(crate) mod config;
pub(crate) mod config_action;
pub(crate) mod confirm;
pub(crate) mod coord;
pub(crate) mod cp;
#[cfg(feature = "line2")]
pub(crate) mod creator;
pub(crate) mod credentials;
pub(crate) mod ctx;
#[cfg(feature = "decision-inbox")]
pub(crate) mod decision;
#[cfg(feature = "decision-inbox")]
mod decision_live;
pub(crate) mod detach;
pub(crate) mod doctor;
pub(crate) mod download;
pub(crate) mod duration;
pub(crate) mod enroll;
pub(crate) mod fleet;
pub(crate) mod forward;
mod forward_agent;
mod forward_list;
mod forward_pane;
mod forward_remote;
pub(crate) mod gen_reference_docs;
pub(crate) mod git;
pub(crate) mod git_checkout;
pub(crate) mod host;
pub(crate) mod json_err;
pub(crate) mod kill;
pub(crate) mod launch;
pub(crate) mod listening;
pub(crate) mod logs;
pub(crate) mod ls;
pub(crate) mod lua;
pub(crate) mod man;
pub(crate) mod migrate;
pub(crate) mod mission;
pub(crate) mod mission_project;
pub(crate) mod mission_start;
pub(crate) mod native_terminal;
pub(crate) mod new;
pub(crate) mod omarchy;
pub(crate) mod open_url;
pub(crate) mod org;
pub(crate) mod organize;
pub(crate) mod pair;
pub(crate) mod pane;
pub(crate) mod partial;
pub(crate) mod paste;
pub(crate) mod perf;
pub(crate) mod pick;
pub(crate) mod plan_usage;
pub(crate) mod play;
pub(crate) mod plugin;
pub(crate) mod policy;
#[cfg(feature = "line2")]
pub(crate) mod preview_upgrade;
pub(crate) mod process;
pub(crate) mod program_resume;
pub(crate) mod project;
pub(crate) mod public_api;
pub(crate) mod published;
pub(crate) mod read_kind;
pub(crate) mod rec;
pub(crate) mod relay;
pub(crate) mod remote;
pub(crate) mod remote_target;
pub(crate) mod rename;
pub(crate) mod reopen;
pub(crate) mod report;
pub(crate) mod resize;
pub(crate) mod resource;
pub(crate) mod resume_then_shell;
pub(crate) mod run;
pub(crate) mod runtime_info;
pub(crate) mod satellite;
pub(crate) mod search;
pub(crate) mod send_keys;
pub(crate) mod server;
pub(crate) mod server_target;
pub(crate) mod service;
pub(crate) mod share;
mod share_remote;
pub(crate) mod shell_integration;
pub(crate) mod snapshot;
pub(crate) mod spatial;
pub(crate) mod spawn;
pub(crate) mod ssh_bootstrap;
pub(crate) mod status;
pub(crate) mod stdio_bridge;
pub(crate) mod supervise;
pub(crate) mod tag;
pub(crate) mod terminal;
pub(crate) mod terminfo;
pub(crate) mod theme;
pub(crate) mod toml_registry;
#[cfg(feature = "decision-inbox")]
mod triage;
#[cfg(feature = "line2")]
pub(crate) mod two;
pub(crate) mod update;
pub(crate) mod upgrade;
pub(crate) mod upload;
pub(crate) mod wait;
// Stalled peers for the run/wait deadline tests.
#[cfg(test)]
mod stall_peer;
pub(crate) mod version;
pub(crate) mod watch;
pub(crate) mod whoami;
pub(crate) mod workload;
pub(crate) mod worktree;

/// Default name the `phux server` subcommand pre-seeds, and the name
/// the `phux attach` auto-spawn path requests when the user doesn't
/// provide one. Keeping both halves on a single constant means
/// "`phux` with no arguments after a fresh boot" Just Works.
pub(crate) use phux_config::DEFAULT_SESSION_NAME;

pub(crate) fn unix_time_ms() -> i64 {
    std::time::UNIX_EPOCH
        .elapsed()
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

/// The verb's display name when the resolved (sub)command never dials a
/// server socket, or `None` when it consumes the root `--socket` global.
///
/// `--socket` is declared once, `global`, on the root `Cli`,
/// so clap accepts it on every invocation path — including the
/// verbs that are pure local operations (config scaffolding, registry
/// edits, completions). Those must refuse a provided `--socket` rather
/// than silently ignore it: a user who typed `phux pair --socket X`
/// believes the flag did something. `main` turns a `Some` from here into
/// a one-line teaching error.
#[allow(
    clippy::match_same_arms,
    clippy::too_many_lines,
    reason = "one arm per verb, grouped by namespace; merging arms across namespaces would hide which verbs are listed"
)]
pub(crate) const fn socketless_verb(command: &Command) -> Option<&'static str> {
    match command {
        Command::Agent(AgentArgs { action }) => match action {
            agent::AgentAction::InstallClaude { .. } => Some("agent install-claude"),
            agent::AgentAction::UninstallClaude { .. } => Some("agent uninstall-claude"),
            agent::AgentAction::InstallShim { .. } => Some("agent install-shim"),
            agent::AgentAction::UninstallShim { .. } => Some("agent uninstall-shim"),
            agent::AgentAction::HookPayload => Some("agent hook-payload"),
            agent::AgentAction::HookTranscript => Some("agent hook-transcript"),
            _ => None,
        },
        Command::Config(ConfigArgs { action }) => match action {
            config_action::ConfigAction::Distro { .. } => Some("config distro"),
            config_action::ConfigAction::ImportTmux { .. } => Some("config import-tmux"),
            config_action::ConfigAction::Init { .. } => Some("config init"),
            config_action::ConfigAction::Path { .. } => Some("config path"),
            config_action::ConfigAction::ShellIntegration { .. } => {
                Some("config shell-integration")
            }
            config_action::ConfigAction::Check { .. } => Some("config check"),
            config_action::ConfigAction::Show { .. } => Some("config show"),
            config_action::ConfigAction::Keys { .. } => Some("config keys"),
            config_action::ConfigAction::Settings { .. } => Some("config settings"),
            config_action::ConfigAction::Set { .. } => Some("config set"),
            config_action::ConfigAction::Unset { .. } => Some("config unset"),
            config_action::ConfigAction::Plugins { .. } => Some("config plugins"),
            config_action::ConfigAction::Labs { .. } => Some("config labs"),
            config_action::ConfigAction::Run { .. } => Some("config run"),
            // `agents` best-effort reads live state; `reload` rings the
            // server doorbell.
            config_action::ConfigAction::Agents { .. }
            | config_action::ConfigAction::Reload { .. } => None,
        },
        Command::Archive(ArchiveArgs { action }) => match action {
            ArchiveAction::Import { plan: true, .. } => Some("archive import --plan"),
            ArchiveAction::Import { .. } | ArchiveAction::Export { .. } => None,
        },
        Command::Service(ServiceArgs { action }) => match action {
            // `install` bakes the socket into the generated unit.
            ServiceAction::Install { .. } => None,
            // `reconcile` reads the socket out of the unit it is reconciling —
            // the only socket whose liveness is relevant — so a `--socket` on
            // the command line would be silently ignored.
            ServiceAction::Reconcile { .. } => Some("service reconcile"),
            ServiceAction::Uninstall { .. } => Some("service uninstall"),
            ServiceAction::Status { .. } => Some("service status"),
            ServiceAction::Logs { .. } => Some("service logs"),
            ServiceAction::PruneLogs { .. } => Some("service prune-logs"),
        },
        Command::Plugin(PluginArgs { action }) => plugin::socketless(action),
        Command::Lua(LuaArgs { action }) => lua::socketless(action),
        // `set` rings the reload doorbell after editing the file.
        Command::Theme(ThemeArgs { action }) => match action {
            ThemeAction::Set { .. } => None,
            ThemeAction::List { .. }
            | ThemeAction::Show { .. }
            | ThemeAction::Install { .. }
            | ThemeAction::Remove { .. } => Some("theme"),
        },
        // `setup` and `remove` ring the reload doorbell.
        Command::Omarchy(OmarchyArgs { action }) => match action {
            OmarchyAction::Setup { .. } | OmarchyAction::Remove { .. } => None,
            OmarchyAction::Status { .. } => Some("omarchy status"),
            OmarchyAction::Keys => Some("omarchy keys"),
        },
        // `setup` and `host` install the entry; nothing dials a server.
        Command::Terminfo(..) => Some("terminfo"),
        Command::Host(..) => Some("host"),
        Command::Relay(..) => Some("relay"),
        Command::Policy(..) => Some("policy"),
        // Minting asks the server what it has bound; the
        // lifecycle actions only edit the store.
        Command::Pair(PairArgs { action, .. }) => match action {
            None => None,
            Some(PairAction::Ls) => Some("pair ls"),
            Some(PairAction::Prune { .. }) => Some("pair prune"),
            Some(PairAction::Rotate { .. }) => Some("pair rotate"),
            Some(PairAction::Revoke { .. }) => Some("pair revoke"),
            Some(PairAction::Confirm { .. }) => Some("pair confirm"),
            Some(PairAction::Reject { .. }) => Some("pair reject"),
        },
        Command::Project(ProjectArgs { action }) => match action {
            ProjectAction::Open { .. }
            | ProjectAction::List { .. }
            | ProjectAction::Link { .. }
            | ProjectAction::Unlink { .. } => None,
            ProjectAction::Init { .. } => Some("project init"),
            ProjectAction::Trust { .. } => Some("project trust"),
            ProjectAction::Untrust { .. } => Some("project untrust"),
            ProjectAction::Status { .. } => Some("project status"),
            ProjectAction::Inspect { .. } => Some("project inspect"),
        },
        Command::Workload(..) => Some("workload"),
        Command::Fleet(args) => args.socketless_verb(),
        Command::Share(args) => args.socketless_verb(),
        Command::Completion(..) => Some("completion"),
        Command::Man(..) => Some("man"),
        Command::Mcp(..) => Some("mcp"),
        Command::Skill(..) => Some("skill"),
        Command::Logs(..) => Some("logs"),
        Command::Audit(..) => Some("audit"),
        Command::RuntimeInfo(..) => Some("runtime-info"),
        Command::Report(..) => Some("report"),
        Command::GenReferenceDocs(..) => Some("gen-reference-docs"),
        Command::Claim(..) => Some("claim"),
        Command::Mail(MailArgs { action }) => match action {
            coord::MailAction::Send { .. } => Some("mail send"),
            coord::MailAction::Read { .. } => Some("mail read"),
            coord::MailAction::Ack { .. } => Some("mail ack"),
            coord::MailAction::Wait { .. } => Some("mail wait"),
            coord::MailAction::HookContext { .. } => Some("mail hook-context"),
            coord::MailAction::Release { .. } => Some("mail release"),
            coord::MailAction::Settle { .. } => Some("mail settle"),
        },
        // Every verb starts the keeper, which watches this server, and
        // `start` / `add --start` dial it. `--socket` names that server.
        Command::Mission(..) => None,
        _ => None,
    }
}

/// Quote one word for a POSIX shell, unconditionally (`'` becomes `'\''`).
/// No "looks safe" fast path: paths and native session ids may carry
/// spaces, `$(...)`, or `;`. [`ssh_bootstrap::shell_quote`] is the variant
/// that leaves an already-safe word bare.
pub(crate) fn sh_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Fail fast when `socket_path` cannot fit in a `sockaddr_un`.
///
/// A too-long path can never bind or connect, so naming the platform's
/// UDS path-length limit here beats the downstream misdirection (a 2s
/// auto-spawn timeout, or a raw "path must be shorter than `SUN_LEN`").
/// Prints the diagnostic and returns the failure exit code to bubble.
pub(crate) fn ensure_socket_path_fits(socket_path: &Path) -> Result<(), ExitCode> {
    phux_server::runtime::validate_socket_path_len(socket_path).map_err(|err| {
        error!("{err}");
        ExitCode::FAILURE
    })
}

/// Build a current-thread tokio runtime, or print why and return the
/// failure exit code.
pub(crate) fn cli_runtime() -> Result<tokio::runtime::Runtime, ExitCode> {
    build_cli_runtime().map_err(|err| {
        error!("failed to build runtime: {err}");
        ExitCode::FAILURE
    })
}

/// Drive a verb's async `body` on a fresh [`cli_runtime`].
pub(crate) fn block_on(body: impl Future<Output = ExitCode>) -> ExitCode {
    cli_runtime().map_or_else(|code| code, |rt| rt.block_on(body))
}

/// A current-thread tokio runtime with IO and time enabled, the one every
/// blocking CLI path drives its async client calls on.
pub(crate) fn build_cli_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

/// Send one command over `conn` and return the matching `COMMAND_RESULT`,
/// reporting anything the server interleaved ahead of it.
///
/// The CLI is a request/response consumer: it opens a connection, runs a
/// verb, and exits without attaching or subscribing, so the only frames that
/// can precede an ack here are the ones a handler emits itself. In practice
/// that is the hub's federation degradation notice — one uncorrelated `ERROR`
/// per unreachable satellite, pushed ahead of the merged `GET_STATE` snapshot
/// by `handle_get_state_federated` precisely so the caller can say the view is
/// partial. The loop this replaced discarded them, which turned every
/// federated CLI verb into a confident report of an incomplete fleet.
///
/// Unlike the library paths, this one owns stderr, so it prints rather than
/// logging into a `tracing` subscriber a CLI user has not installed. Any
/// *other* interleaved frame is dropped: on a connection that never attached
/// or subscribed there is no consumer for a `RESOURCE_OUTPUT` or an `EVENT`,
/// and no verb here can act on one.
pub(crate) async fn command_on(
    conn: &mut Connection,
    request_id: u32,
    command: WireCommand,
) -> Result<CommandResult, AttachError> {
    let (result, interleaved) = conn.request(request_id, command).await?.into_parts();
    warn_interleaved_degradation(&phux_client::state::Degradation::from_interleaved(
        &interleaved,
    ));
    Ok(result)
}

/// Print `degradation`'s notices exactly as [`command_on`] always has.
pub(crate) fn warn_interleaved_degradation(degradation: &phux_client::state::Degradation) {
    for message in degradation.notices() {
        warn!("partial results — {message}");
    }
}

#[cfg(test)]
mod tests;
