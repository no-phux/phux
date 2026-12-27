//! `phux resource show|wait|methods` (PHA-406): the resource noun.
//!
//! Each verb is a thin projection over `phux_client::resource`, which owns
//! the wire work and the `--json` documents the MCP adapter shares. This
//! file owns TARGET resolution, the exit-code mapping, and the human text.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::deadline::Deadline;
use phux_client::resource::LookupError;
use phux_client::resource::cursor::Cursor;
use phux_client::resource::methods::ResourceMethods;
use phux_client::resource::show::ResourceDetails;
use phux_client::resource::wait::{ResourceWait, ResourceWaitError, WaitFailure, WaitOutcome};
use phux_config::socket::default_socket_path;
use phux_protocol::ids::ResourceId;

use crate::commands::json_err::{self, CliError, codes};
use crate::commands::{ResourceAction, block_on, parse_selector, resolve_target};
use crate::exit_codes::{EXIT_FAILURE, EXIT_PARTIAL_VIEW, EXIT_USAGE, EXIT_WAIT_TIMEOUT};

/// `target`, else the pane this process runs in, else `None` (the focused
/// pane).
pub(crate) fn target_or_own(
    target: Option<String>,
    socket: &std::path::Path,
) -> Result<Option<String>, super::json_err::Refusal> {
    if target.is_some() {
        return Ok(target);
    }
    crate::environment::default_target_on(socket).map(|own| own.map(|id| format!("@{id}")))
}

/// `phux resource <action>`.
pub(crate) fn run(args: crate::commands::ResourceArgs, socket: Option<PathBuf>) -> ExitCode {
    let local_socket = || socket.clone().unwrap_or_else(default_socket_path);
    let action = args.action;
    match &action {
        ResourceAction::List { session } => run_list(&local_socket(), session),
        ResourceAction::Execution {
            request_json,
            remote,
        } => run_execution(
            super::server_target::ServerSpec {
                socket,
                remote: remote.clone(),
            },
            request_json,
        ),
        ResourceAction::Show { json, target } => {
            // Inside a pane the pane itself is the default target.
            let socket = local_socket();
            let target = match target_or_own(target.clone(), &socket) {
                Ok(target) => target,
                Err(refusal) => return refusal.emit(json.json),
            };
            run_show(&socket, target.as_deref(), json.json)
        }
        ResourceAction::Wait {
            timeout,
            after,
            json,
            target,
        } => run_wait(
            &local_socket(),
            target,
            timeout.map(crate::commands::duration::DurationArg::secs_ceil),
            after.as_deref(),
            json.json,
        ),
        ResourceAction::Methods { json, target } => run_methods(&local_socket(), target, json.json),
    }
}

fn run_list(socket: &Path, session: &str) -> ExitCode {
    use json_err::Refusal;
    let Some(key) = phux_protocol::ids::SessionKey::parse(session) else {
        return Refusal::new(
            codes::CLI_ERROR,
            "invalid session key",
            "Use the full key from `phux ls --json`.",
            EXIT_USAGE,
        )
        .emit(true);
    };
    block_on(async {
        match phux_client::resource::show::list_session(socket, key).await {
            Ok(resources) => crate::output::json(&resources),
            Err(error) => Refusal::new(
                codes::CLI_ERROR,
                error.to_string(),
                "Check the session key and server socket.",
                EXIT_FAILURE,
            )
            .emit(true),
        }
    })
}

fn run_execution(target: super::server_target::ServerSpec, request_json: &str) -> ExitCode {
    use phux_client::resource::execution::ExecutionError;
    use phux_protocol::api::ExecutionResultRequest;
    let request = match serde_json::from_str::<ExecutionResultRequest>(request_json) {
        Ok(request) => request,
        Err(error) => {
            return execution_error(&ExecutionError::InvalidJson(error), EXIT_USAGE);
        }
    };
    let (rt, target) = match target.prepare("resource execution", true) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    rt.block_on(execution_result(&target.dial(), &request))
}

pub(super) async fn execution_result(
    dial: &phux_client::attach::connection::Dial,
    request: &phux_protocol::api::ExecutionResultRequest,
) -> ExitCode {
    use phux_client::resource::execution::{ExecutionError, result_on};
    use phux_protocol::api::ExecutionResultStatus;

    match result_on(dial, request).await {
        Ok(result) => {
            let code = crate::output::json(&result);
            if code == ExitCode::SUCCESS && result.status == ExecutionResultStatus::TimedOut {
                return ExitCode::from(EXIT_WAIT_TIMEOUT);
            }
            code
        }
        Err(error) => {
            let code = if matches!(error, ExecutionError::Invalid(_)) {
                EXIT_USAGE
            } else {
                EXIT_FAILURE
            };
            execution_error(&error, code)
        }
    }
}

fn execution_error(error: &phux_client::resource::execution::ExecutionError, exit: u8) -> ExitCode {
    eprintln!(
        "{}",
        serde_json::to_value(error.document()).unwrap_or_default()
    );
    ExitCode::from(exit)
}

/// Resolve TARGET to one resource. A direct id (`@N`, `host/@N`) names
/// itself without a lookup, so a wait can address a resource that has
/// already closed; any other selector resolves against the live inventory
/// like every other one-pane verb.
pub(super) async fn resolve(
    socket: &Path,
    target: Option<&str>,
    verb: &str,
    json: bool,
) -> Result<ResourceId, ExitCode> {
    let selector = parse_selector(target, json)?;
    if let Some(id) = selector.explicit_id() {
        return Ok(id);
    }
    resolve_target(socket, &selector, verb)
        .await
        .map_err(|refusal| refusal.emit(json))
}

fn run_show(socket: &Path, target: Option<&str>, json: bool) -> ExitCode {
    block_on(async {
        if let Some(key) = target
            .and_then(|target| target.strip_prefix('^'))
            .and_then(phux_protocol::ids::ResourceKey::parse)
        {
            return show_key(socket, key, json).await;
        }
        let id = match resolve(socket, target, "resource show", json).await {
            Ok(id) => id,
            Err(code) => return code,
        };
        match phux_client::resource::show::show(socket, &id).await {
            Ok(details) => print_show(&details, json),
            Err(err) => report_lookup_error(json, socket, "resource show", &err),
        }
    })
}

async fn show_key(socket: &Path, key: phux_protocol::ids::ResourceKey, json: bool) -> ExitCode {
    match phux_client::resource::show::show_key(socket, key).await {
        Ok(details) => {
            if json {
                return crate::output::json(&details);
            }
            outln!("resource: ^{}", details.resource);
            outln!("session: ^{}", details.session);
            if let Some(execution) = details.execution {
                outln!(
                    "execution: {}",
                    serde_json::to_value(execution).unwrap_or_default()
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => json_err::Refusal::new(
            error.code(),
            error.to_string(),
            "use the full durable resource key on its owning authority; \
             removed or out-of-scope records are absent",
            EXIT_FAILURE,
        )
        .emit(json),
    }
}

fn run_methods(socket: &Path, target: &str, json: bool) -> ExitCode {
    block_on(async {
        let id = match resolve(socket, Some(target), "resource methods", json).await {
            Ok(id) => id,
            Err(code) => return code,
        };
        match phux_client::resource::methods::methods(socket, &id).await {
            Ok(report) => print_methods(&report, json),
            Err(err) => report_lookup_error(json, socket, "resource methods", &err),
        }
    })
}

fn run_wait(
    socket: &Path,
    target: &str,
    timeout: Option<u64>,
    after: Option<&str>,
    json: bool,
) -> ExitCode {
    let after = match after.map(str::parse::<Cursor>).transpose() {
        Ok(after) => after,
        Err(err) => return invalid_cursor(json, &err),
    };
    block_on(async {
        let deadline = Deadline::new(timeout.map(Duration::from_secs));
        // Resolution shares the budget but always gets the first-read floor,
        // so `--timeout 0` still answers once, as `phux wait` does.
        let first_read = deadline.floored(phux_client::wait::FIRST_READ_FLOOR);
        let id = match first_read
            .run(resolve(socket, Some(target), "resource wait", json))
            .await
        {
            Some(Ok(id)) => id,
            Some(Err(code)) => return code,
            None => {
                return json_err::Refusal::new(
                    codes::TIMED_OUT,
                    format!("resource wait timed out resolving {target}"),
                    "raise `--timeout`, or check the server with `phux status`",
                    EXIT_WAIT_TIMEOUT,
                )
                .emit(json);
            }
        };
        let wait =
            phux_client::resource::wait::wait_for_exit(socket, id, after.as_ref(), first_read)
                .await;
        match wait {
            Ok(wait) => report_wait(&wait, json),
            Err(err) => report_wait_failure(json, socket, &err),
        }
    })
}

pub(crate) fn invalid_cursor(json: bool, err: &dyn std::fmt::Display) -> ExitCode {
    json_err::Refusal::new(
        codes::INVALID_CURSOR,
        err.to_string(),
        "pass the `cursor` a previous `phux resource wait` or `phux watch` printed, \
             or omit --after",
        EXIT_USAGE,
    )
    .emit(json)
}

fn report_wait(wait: &ResourceWait, json: bool) -> ExitCode {
    if wait.cursor_void {
        warn!(
            "resource wait: the --after cursor belongs to another server run; \
             answered from the resource's current state instead"
        );
    }
    let code = if json {
        crate::output::json(&wait.to_json())
    } else {
        print_wait_human(wait)
    };
    if code != ExitCode::SUCCESS {
        return code;
    }
    ExitCode::from(wait_exit_code(wait.outcome))
}

const fn wait_exit_code(outcome: WaitOutcome) -> u8 {
    match outcome {
        WaitOutcome::Exited => crate::exit_codes::EXIT_SUCCESS,
        WaitOutcome::Gone => EXIT_FAILURE,
        WaitOutcome::TimedOut => EXIT_WAIT_TIMEOUT,
    }
}

fn print_wait_human(wait: &ResourceWait) -> ExitCode {
    let resource = crate::commands::attach::far::address(&wait.resource);
    let resume = wait
        .cursor
        .as_ref()
        .map_or_default(|cursor| format!("; resume with --after {cursor}"));
    match wait.outcome {
        WaitOutcome::Exited => outln!("{resource} exited: {}", describe_exit(wait)),
        WaitOutcome::Gone => {
            error!(
                "{resource} is gone: it is not in the inventory and no event reported \
                 how it ended"
            );
            hint!(
                "spawn with `phux spawn --retain` to keep an exited pane inspectable, or \
                 pass --after with an earlier cursor to replay a close the server still holds"
            );
        }
        WaitOutcome::TimedOut => error!(
            "resource wait timed out after {}s{resume}",
            wait.waited.as_secs()
        ),
    }
    ExitCode::SUCCESS
}

fn describe_exit(wait: &ResourceWait) -> String {
    let exit = wait.exit.clone().unwrap_or_default();
    let how = match (exit.status, exit.signal) {
        (Some(status), _) => format!("status {status}"),
        (None, Some(signal)) => format!("signal {signal}"),
        (None, None) => "status unknown".to_owned(),
    };
    let retained = if wait.retained { " (retained)" } else { "" };
    format!("{how}{retained}")
}

fn print_show(details: &ResourceDetails, json: bool) -> ExitCode {
    let doc = details.to_json();
    if json {
        return crate::output::json(&doc);
    }
    for key in [
        "resource",
        "kind",
        "parent",
        "session",
        "title",
        "cwd",
        "lifecycle",
        "exit",
        "input_holder",
        "viewers",
        "process",
        "tags",
        "notify",
        "agent",
        "program_status",
        "controller",
        "sized_by",
        "notes",
        "agent_session",
    ] {
        if let Some(line) = human_field(&doc, key) {
            outln!("{line}");
        }
    }
    if let Some(line) = details.ports.as_deref().and_then(ports_line) {
        outln!("{line}");
    }
    warn_unreachable(&details.unreachable);
    ExitCode::SUCCESS
}

/// `key: value` for a non-null field; strings unquoted, the rest compact
/// JSON.
fn human_field(doc: &serde_json::Value, key: &str) -> Option<String> {
    let value = doc.get(key).filter(|value| !value.is_null())?;
    // ADR-0127: a Terminal nobody watches as a viewer says nothing, rather
    // than a `viewers: []` line on every record.
    if key == "viewers" && value.as_array().is_some_and(Vec::is_empty) {
        return None;
    }
    let text = value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned);
    let text = if key == "program_status" {
        text.chars()
            .filter(|ch| !phux_protocol::text::is_bidi_control(*ch))
            .collect()
    } else {
        text
    };
    Some(format!("{key}: {text}"))
}

/// `ports: 127.0.0.1:5173 (pid 43), [::]:3000 (pid 9)`; nothing when the
/// pane listens on none.
pub(crate) fn ports_line(ports: &[phux_client::ports::ListeningPort]) -> Option<String> {
    if ports.is_empty() {
        return None;
    }
    let listed: Vec<String> = ports
        .iter()
        .map(|entry| {
            let address = std::net::SocketAddr::new(entry.address, entry.port);
            format!("{address} (pid {})", entry.pid)
        })
        .collect();
    Some(format!("ports: {}", listed.join(", ")))
}

fn print_methods(report: &ResourceMethods, json: bool) -> ExitCode {
    if json {
        return crate::output::json(&report.to_json());
    }
    for judged in &report.methods {
        let entry = judged.to_json();
        let facet = entry["facet"].as_str().unwrap_or_default();
        let verb = entry["verb"].as_str().unwrap_or_default();
        let state = judged.unavailable.map_or_else(
            || "available".to_owned(),
            |why| format!("unavailable ({})", why.as_str()),
        );
        outln!("{:<28}{facet:<15}{verb:<22}{state}", judged.method.name);
    }
    ExitCode::SUCCESS
}

fn warn_unreachable(notices: &[String]) {
    for message in notices {
        warn!("partial results — {message}");
    }
}

fn report_lookup_error(json: bool, socket: &Path, verb: &str, err: &LookupError) -> ExitCode {
    match err {
        LookupError::Attach(err) => json_err::report_no_server(json, err, socket, verb),
        LookupError::NotFound { unreachable, .. } if unreachable.is_empty() => {
            json_err::Refusal::new(
                codes::NO_SUCH_TARGET,
                err.to_string(),
                "`phux ls --json` lists the resources this server holds",
                EXIT_FAILURE,
            )
            .emit(json)
        }
        LookupError::NotFound { unreachable, .. } => partial_view(json, unreachable),
    }
}

fn partial_view(json: bool, notices: &[String]) -> ExitCode {
    json_err::emit(json, &partial_view_error(notices), EXIT_PARTIAL_VIEW)
}

fn partial_view_error(notices: &[String]) -> CliError {
    CliError::new(
        codes::PARTIAL_VIEW,
        format!(
            "the resource is not in this server's view, but the view is incomplete ({})",
            notices.join("; ")
        ),
        "retry once the federation link is back; the resource may exist",
    )
}

/// Report a wait that could not answer, naming the cursor it reached so a
/// wait against the same server run can resume instead of starting over.
fn report_wait_failure(json: bool, socket: &Path, err: &ResourceWaitError) -> ExitCode {
    let (mut failure, code) = match &err.cause {
        WaitFailure::Attach(cause) => (
            json_err::no_server_error(cause, socket, "resource wait"),
            EXIT_FAILURE,
        ),
        WaitFailure::PartialView(notices) => (partial_view_error(notices), EXIT_PARTIAL_VIEW),
        WaitFailure::Denied(message) => (
            CliError::new(
                codes::PERMISSION_DENIED,
                format!(
                    "the server refused to let this connection observe the resource: {message}"
                ),
                "the connection's scope must allow observing this resource to wait on it",
            ),
            EXIT_USAGE,
        ),
    };
    if let Some(cursor) = &err.cursor {
        failure.remedy = format!("{}; resume with --after {cursor}", failure.remedy);
    }
    json_err::emit(json, &failure, code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_viewer_list_prints_only_when_someone_watches() {
        let nobody = serde_json::json!({ "viewers": [] });
        assert_eq!(human_field(&nobody, "viewers"), None);
        let watched = serde_json::json!({ "viewers": [5, 6] });
        assert_eq!(
            human_field(&watched, "viewers").as_deref(),
            Some("viewers: [5,6]")
        );
    }

    #[test]
    fn ports_print_as_socket_addresses_and_none_says_nothing() {
        let ports = phux_client::ports::parse_ports(
            br#"{"ports":[{"port":3000,"address":"::","family":"ipv6","pid":9},
                {"port":5173,"address":"127.0.0.1","family":"ipv4","pid":43}]}"#,
        )
        .expect("parses");
        assert_eq!(
            ports_line(&ports).as_deref(),
            Some("ports: [::]:3000 (pid 9), 127.0.0.1:5173 (pid 43)")
        );
        assert_eq!(ports_line(&[]), None);
    }

    #[test]
    fn program_status_human_output_disarms_bidi_without_changing_json() {
        let document = serde_json::json!({
            "program_status": { "active": { "msg": "approve \u{202e}prod\u{202c}" } }
        });
        let line = human_field(&document, "program_status").unwrap();
        assert!(!line.chars().any(phux_protocol::text::is_bidi_control));
        assert!(line.contains("approve prod"));
        assert_eq!(
            document["program_status"]["active"]["msg"],
            "approve \u{202e}prod\u{202c}"
        );
    }

    #[test]
    fn wait_outcomes_map_to_the_documented_exit_codes() {
        assert_eq!(wait_exit_code(WaitOutcome::Exited), 0);
        assert_eq!(wait_exit_code(WaitOutcome::Gone), 1);
        assert_eq!(wait_exit_code(WaitOutcome::TimedOut), 124);
    }

    #[test]
    fn a_malformed_cursor_is_a_usage_error_before_any_connection() {
        let socket = std::path::Path::new("/nonexistent/phux.sock");
        let code = run_wait(socket, "@1", Some(1), Some("not-a-cursor"), true);
        assert_eq!(code, ExitCode::from(EXIT_USAGE));
    }
}
