mod action;
pub(crate) mod action_flags;
mod answer;
pub(crate) mod fork;
mod hook_payload;
mod hook_transcript;
mod list;
mod native_host;
mod notify;
mod offline;
mod prompt;
mod questions;
mod record;
mod report_state;
mod seen;
// AgentSession resource verbs; unrelated to `session.rs`, the
// provider-native resume record in L3 metadata.
mod native_control;
pub(crate) mod resource_session;
mod send_keys;
mod session;
pub(crate) mod shim;
pub(crate) mod start;
pub(crate) mod tree;
pub(crate) mod turn;
mod wait;

use std::path::PathBuf;
use std::process::ExitCode;

pub(crate) use self::action::AgentAction;
pub(crate) use self::record::fetch_agent_index;
pub(crate) use self::session::{PreparedAgentSession, prepare_for_launch};

#[allow(
    clippy::too_many_lines,
    reason = "one dispatch arm per agent verb; splitting the match hides the verb table"
)]
pub(crate) fn run(args: crate::commands::AgentArgs, socket: Option<PathBuf>) -> ExitCode {
    match args.action {
        AgentAction::Explain {
            flags:
                ref flags @ action_flags::ExplainFlags {
                    file: Some(ref path),
                    ..
                },
        } => offline::run(path, flags),
        AgentAction::InstallClaude {
            flags: action_flags::InstallClaudeFlags { shell, real, json },
        } => crate::output::prose_as_json(json, "agent install-claude", || {
            shim::run_install_claude(shell.as_deref(), real.as_deref())
        }),
        AgentAction::UninstallClaude { json } => {
            crate::output::prose_as_json(json, "agent uninstall-claude", shim::run_uninstall_claude)
        }
        AgentAction::InstallShim { flags } => shim::run_install_shim(&flags),
        AgentAction::UninstallShim {
            flags: action_flags::UninstallShimFlags { agent, json },
        } => shim::run_uninstall_shim(&agent, json),
        AgentAction::Usage {
            flags:
                action_flags::UsageFlags {
                    json,
                    publish,
                    refresh,
                },
        } => crate::commands::plan_usage::run_usage(json, publish, refresh, socket),
        AgentAction::Stats { publish } => crate::commands::agent_stats::run(publish, socket),
        AgentAction::HookPayload => hook_payload::run(),
        // A hook that fails would stop the agent.
        AgentAction::HookRecap(_) => ExitCode::SUCCESS,
        AgentAction::HookTranscript => hook_transcript::run(),
        // The server has the others.
        action => {
            let command = crate::commands::Command::Agent(crate::commands::AgentArgs { action });
            crate::commands::two::refused(&command)
        }
    }
}

/// Run `phux agent` as parsed.
#[cfg(test)]
mod client_contract;
