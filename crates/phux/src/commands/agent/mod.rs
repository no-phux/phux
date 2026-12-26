mod action;
pub(crate) mod action_flags;
mod answer;
pub(crate) mod fork;
mod hook_payload;
mod hook_recap;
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
#[cfg(feature = "line2")]
pub(crate) mod turn;
mod wait;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::agent::detect::{AgentStateReport, agents_document};
use phux_client::agent::reads::{self, ReadError};
use phux_client::state::Degradation;
use phux_config::socket::default_socket_path;
use phux_protocol::wire::info::SessionSnapshot;

use crate::commands::targets::own_or_focused;
use crate::commands::{cli_runtime, json_err, parse_selector, partial};

use self::record::{run_agent_clear, run_agent_set};

pub(crate) use self::action::AgentAction;
pub(crate) use self::notify::{run_notify, run_notify_mode};
pub(crate) use self::record::fetch_agent_index;
pub(crate) use self::seen::run_seen;
pub(crate) use self::session::{PreparedAgentSession, prepare_for_launch};

#[allow(
    clippy::too_many_lines,
    reason = "one dispatch arm per agent verb; splitting the match hides the verb table"
)]
pub(crate) fn run_agent(action: &AgentAction, socket: Option<PathBuf>) -> ExitCode {
    match action {
        AgentAction::Host => native_host::run(),
        AgentAction::Questions { target } => questions::current(target, socket),
        AgentAction::RespondQuestion { request_json } => questions::respond(request_json, socket),
        AgentAction::QuestionReceipt {
            question_json,
            operation_id,
        } => questions::receipt(question_json, operation_id, socket),
        AgentAction::NativeCommand { target, flags } => native_control::run(target, flags, socket),
        AgentAction::List { flags } => list::run(flags, socket),
        // `--file` is the offline manifest debugger: no server needed.
        AgentAction::Explain {
            flags:
                flags @ action_flags::ExplainFlags {
                    file: Some(path), ..
                },
        } => offline::run(path, flags),
        AgentAction::Show { target, json } => {
            run_agent_one(target.as_deref(), *json, AgentView::Show, socket)
        }
        AgentAction::Explain {
            flags: action_flags::ExplainFlags { target, json, .. },
        } => run_agent_one(target.as_deref(), *json, AgentView::Explain, socket),
        AgentAction::Set { target, flags } => run_agent_set(target.as_deref(), flags, socket),
        AgentAction::ReportState {
            target,
            state,
            json,
        } => crate::output::prose_as_json(*json, "agent report-state", || {
            report_state::run(target, state, socket)
        }),
        AgentAction::Answer { target, flags } => answer::run_agent_answer(target, flags, socket),
        AgentAction::Start {
            name,
            args,
            flags:
                action_flags::StartFlags {
                    kind,
                    target,
                    integration,
                    timeout,
                    no_wait,
                    force,
                    json,
                },
        } => start::start(
            &start::StartRequest {
                name,
                kind,
                target,
                integration: integration.as_deref(),
                timeout: timeout.map(crate::commands::duration::DurationArg::secs_ceil),
                no_wait: *no_wait,
                force: *force,
                json: *json,
                args,
            },
            socket,
        ),
        // `--split` is the default placement; the parser refuses both.
        AgentAction::Fork {
            target,
            split,
            tab,
            json,
        } => fork::run(target, *tab && !*split, *json, socket),
        AgentAction::Clear { target, json } => run_agent_clear(target.as_deref(), *json, socket),
        AgentAction::Session { action } => match action {
            resource_session::SessionAction::Open {
                target,
                provider,
                native_id,
                json,
            } => resource_session::run_session_open(
                target,
                provider,
                native_id.as_deref(),
                *json,
                socket,
            ),
            resource_session::SessionAction::Close { target, json } => {
                resource_session::run_session_close(target, *json, socket)
            }
        },
        AgentAction::Emit { target, flags } => resource_session::run_emit(target, flags, socket),
        AgentAction::Log { target, flags } => resource_session::run_log(target, flags, socket),
        AgentAction::Tree { action } => tree::run_tree(action, socket),
        AgentAction::Surface { action } => tree::run_surface(action, socket),
        AgentAction::Doc { action } => tree::run_doc(action, socket),
        AgentAction::Page { action } => tree::run_page(action, socket),
        AgentAction::App { action } => tree::run_app(action, socket),
        AgentAction::Display { action } => tree::run_display(action, socket),
        AgentAction::Wait { target, flags } => {
            wait::run_agent_wait(target.as_deref(), flags, socket)
        }
        AgentAction::Prompt {
            target,
            text,
            flags,
        } => prompt::run_agent_prompt(target, text, flags, socket),
        AgentAction::SendKeys {
            target,
            keys,
            flags,
        } => send_keys::run_agent_send_keys(target, keys, flags, socket),
        AgentAction::InstallClaude {
            flags: action_flags::InstallClaudeFlags { shell, real, json },
        } => crate::output::prose_as_json(*json, "agent install-claude", || {
            shim::run_install_claude(shell.as_deref(), real.as_deref())
        }),
        AgentAction::UninstallClaude { json } => crate::output::prose_as_json(
            *json,
            "agent uninstall-claude",
            shim::run_uninstall_claude,
        ),
        AgentAction::InstallShim { flags } => shim::run_install_shim(flags),
        AgentAction::UninstallShim {
            flags: action_flags::UninstallShimFlags { agent, json },
        } => shim::run_uninstall_shim(agent, *json),
        AgentAction::Usage {
            flags:
                action_flags::UsageFlags {
                    json,
                    publish,
                    refresh,
                },
        } => crate::commands::plan_usage::run_usage(*json, *publish, *refresh, socket),
        AgentAction::Stats { publish } => crate::commands::agent_stats::run(*publish, socket),
        AgentAction::HookPayload => hook_payload::run(),
        AgentAction::HookTranscript => hook_transcript::run(),
        AgentAction::HookRecap { target } => hook_recap::run(target, socket),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentView {
    Show,
    Explain,
}

fn run_agent_one(
    target: Option<&str>,
    json: bool,
    view: AgentView,
    socket: Option<PathBuf>,
) -> ExitCode {
    let selector = match parse_selector(target, json) {
        Ok(selector) => selector,
        Err(code) => return code,
    };
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let selector = match own_or_focused(selector, &socket_path) {
        Ok(selector) => selector,
        Err(refusal) => return refusal.emit(json),
    };
    block_on(async move {
        let mut notices = Vec::new();
        let result = reads::show(&socket_path, &selector, &mut notices).await;
        warn_partial_records(&notices);
        match result {
            Ok(projection) => {
                partial::warn_partial_view("agent", &projection.degradation);
                print_agent_states(&projection.reports, json, view)
            }
            Err(err) => report_read_error(json, &err, target, &socket_path, "agent"),
        }
    })
}

/// Report a level read's failure on the verb's own channels.
fn report_read_error(
    json: bool,
    err: &ReadError,
    target: Option<&str>,
    socket_path: &Path,
    verb: &str,
) -> ExitCode {
    match err {
        ReadError::Transport(err) => json_err::report_no_server(json, err, socket_path, verb),
        ReadError::Resolve(err) => crate::commands::report_agent_resolve_error(json, err, false),
        ReadError::Miss(miss) => partial::report_target_miss(json, target, miss),
        ReadError::Ambiguous(message) => {
            crate::commands::ambiguous_target(message.clone()).emit(json)
        }
    }
}

/// Warn about each record read the projection could only do in part.
fn warn_partial_records(notices: &[String]) {
    for message in notices {
        warn!("partial results — {message}");
    }
}

/// One `GET_STATE`, plus what it could not see. The caller reports a
/// failure on its own channel, so a `--json` verb never gets prose too.
async fn fetch_snapshot(
    socket_path: &Path,
    verb: &str,
) -> Result<(SessionSnapshot, Degradation), phux_client::attach::AttachError> {
    phux_client::state::get_state(socket_path)
        .await
        .map(phux_client::state::StateView::into_parts)
        .inspect_err(|err| tracing::debug!(error = %err, verb, "session state read failed"))
}

/// Drive `future` on the CLI runtime, or report why it could not be built.
fn block_on(future: impl Future<Output = ExitCode>) -> ExitCode {
    cli_runtime().map_or_else(|code| code, |rt| rt.block_on(future))
}

/// Run an agent resource command to an exit status. A setup failure or a
/// refusal that the command already reported carries its own status.
fn run_command(command: impl std::future::Future<Output = Result<ExitCode, ExitCode>>) -> ExitCode {
    cli_runtime()
        .and_then(|rt| rt.block_on(command))
        .unwrap_or_else(|code| code)
}

fn print_agent_states(states: &[AgentStateReport], json: bool, view: AgentView) -> ExitCode {
    if json {
        return match serde_json::to_string_pretty(&agents_document(states)) {
            Ok(rendered) => {
                outln!("{rendered}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                error!("could not render agent JSON: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if states.is_empty() {
        outln!(
            "No panes are reporting agents. Run `phux launch --list` to see what you can start."
        );
        return ExitCode::SUCCESS;
    }
    for state in states {
        outln!(
            "{}\t{}\t{}\t{}\t{:.2}\t{}",
            state.terminal,
            state.agent.id,
            state.address_column(),
            state.state,
            state.confidence,
            state.explanation
        );
        if view == AgentView::Explain {
            for source in &state.sources {
                outln!(
                    "  - {} {:.2}: {} ({})",
                    source.kind,
                    source.confidence,
                    source.signal,
                    source.observed
                );
            }
        }
    }
    ExitCode::SUCCESS
}

/// Run `phux agent` as parsed.
pub(crate) fn run(
    args: crate::commands::AgentArgs,
    socket: Option<std::path::PathBuf>,
) -> ExitCode {
    let crate::commands::AgentArgs { action } = args;
    run_agent(&action, socket)
}

#[cfg(test)]
mod client_contract;
