//! Foreground, live-only reactions to the pane watch stream.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::watch::{EVENT_NAMES, WatchEvent, WatchOutcome, event_name, watch_live_async};
use phux_config::socket::default_socket_path;
use phux_protocol::{
    ids::ResourceId,
    wire::frame::{AgentEvent, ResourceLifecycle},
};
use tokio::signal::unix::{SignalKind, signal};

use super::SERVER_EVENT_NAMES;
use super::render::watch_event_json;
use crate::commands::{OnArgs, cli_runtime, json_err, parse_selector, resolve_target};

mod handler;

pub(crate) const HANDLER_TIMEOUT: Duration = Duration::from_secs(30);
const GAPS: [&str; 2] = ["journal_gap", "source_gap"];

/// Only journal events can fire handlers. Gaps stop the subscription and
/// server-wide events never reach a pane's stream.
fn dispatchable(name: &str) -> bool {
    !GAPS.contains(&name) && !SERVER_EVENT_NAMES.contains(&name)
}

/// Why `phux on EVENT` can never fire, before touching the network; a
/// server-wide name is pointed at `phux watch --all`.
fn event_refusal(event: &str) -> Option<json_err::Refusal> {
    if EVENT_NAMES.contains(&event) && dispatchable(event) {
        return None;
    }
    if SERVER_EVENT_NAMES.contains(&event) {
        return Some(json_err::Refusal::new(
            json_err::codes::USAGE_ERROR,
            format!("'{event}' is a server-wide event; `phux on` follows one pane"),
            format!("wait for it with `phux watch --all --until {event}`"),
            crate::exit_codes::EXIT_USAGE,
        ));
    }
    let names: Vec<_> = EVENT_NAMES
        .iter()
        .copied()
        .filter(|name| dispatchable(name))
        .collect();
    Some(json_err::Refusal::new(
        json_err::codes::UNKNOWN_EVENT_NAME,
        format!("'{event}' is not a dispatchable event"),
        format!("use one of: {}", names.join(", ")),
        crate::exit_codes::EXIT_USAGE,
    ))
}

pub(crate) fn run(args: &OnArgs, socket: Option<PathBuf>) -> ExitCode {
    if let Some(refusal) = event_refusal(&args.event) {
        return refusal.emit(false);
    }
    let rt = match cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    let socket = socket.unwrap_or_else(default_socket_path);
    rt.block_on(supervise(&socket, args))
}

async fn supervise(socket: &Path, args: &OnArgs) -> ExitCode {
    let signals = || {
        Ok::<_, io::Error>((
            signal(SignalKind::interrupt())?,
            signal(SignalKind::terminate())?,
            signal(SignalKind::hangup())?,
        ))
    };
    let (mut interrupt, mut terminate, mut hangup) = match signals() {
        Ok(signals) => signals,
        Err(err) => {
            error!("on: could not watch for cancellation: {err}");
            return ExitCode::FAILURE;
        }
    };
    tokio::select! {
        biased;
        _ = interrupt.recv() => ExitCode::SUCCESS,
        _ = terminate.recv() => ExitCode::SUCCESS,
        _ = hangup.recv() => ExitCode::SUCCESS,
        code = listen(socket, args) => code,
    }
}

async fn listen(socket: &Path, args: &OnArgs) -> ExitCode {
    let selector = match parse_selector(args.target.as_deref(), false) {
        Ok(selector) => selector,
        Err(code) => return code,
    };
    let target = match resolve_target(socket, &selector, "on").await {
        Ok(target) => target,
        Err(refusal) => return refusal.emit(false),
    };
    if !target.is_local() {
        error!("on: run this command on the server that owns the pane");
        return ExitCode::FAILURE;
    }
    // Watch anchors to the current journal head, covering the race between
    // reading that head and subscribing. Never take a caller's replay cursor.
    dispatch_events(socket, target, args).await
}

async fn dispatch_events(socket: &Path, target: ResourceId, args: &OnArgs) -> ExitCode {
    let mut failure = None;
    let result = watch_live_async(socket, target.clone(), async |item| {
        match react(&item, &args.event, &args.command).await {
            Ok(()) => !closes_target(&item, &target),
            Err(err) => {
                failure = Some(err);
                false
            }
        }
    })
    .await;
    if let Some(err) = failure {
        error!("on: {err}");
        return ExitCode::FAILURE;
    }
    match result {
        Ok(WatchOutcome::Stopped) => ExitCode::SUCCESS,
        Ok(WatchOutcome::Ended | WatchOutcome::TimedOut) => {
            error!("on: event stream ended; no reconnect or replay was attempted");
            ExitCode::FAILURE
        }
        Err(err @ AttachError::Io(_)) => json_err::report_no_server(false, &err, socket, "on"),
        Err(err) => {
            error!("on: event stream failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn closes_target(item: &WatchEvent, target: &ResourceId) -> bool {
    // The watch also sees lifecycle events for children of this pane.
    item.terminal.as_ref() == Some(target)
        && matches!(
            item.event,
            AgentEvent::ResourceClosed { .. }
                | AgentEvent::TerminalControl {
                    lifecycle: ResourceLifecycle::Exited,
                    ..
                }
        )
}

async fn react(item: &WatchEvent, event: &str, argv: &[OsString]) -> Result<(), String> {
    let name = event_name(&item.event);
    if GAPS.contains(&name) {
        let gap = watch_event_json(item).map_err(|err| err.to_string())?;
        return Err(format!("event delivery gap: {gap}"));
    }
    if event == name {
        let line = watch_event_json(item).map_err(|err| err.to_string())?;
        handle(argv, line, HANDLER_TIMEOUT).await?;
    }
    Ok(())
}

/// Run it with one line on its standard input.
pub(crate) async fn handle(
    argv: &[OsString],
    mut line: String,
    timeout: Duration,
) -> Result<(), String> {
    let Some((program, arguments)) = argv.split_first() else {
        return Err("missing handler executable".to_owned());
    };
    line.push('\n');
    let result = tokio::time::timeout(timeout, handler::invoke(program, arguments, &line)).await;
    match result {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(format!("handler failed: {status}")),
        Ok(Err(err)) => Err(format!("could not run handler: {err}")),
        Err(_) => Err(format!("handler timed out after {}s", timeout.as_secs())),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A server-wide event never reaches one pane's stream, so `phux on`
    /// refuses it at once instead of waiting forever.
    #[test]
    fn a_server_wide_event_is_a_usage_error() {
        for event in SERVER_EVENT_NAMES {
            let args = OnArgs {
                event: (*event).to_owned(),
                target: Some("@1".to_owned()),
                command: vec!["/usr/bin/true".into()],
            };
            let code = run(&args, Some(PathBuf::from("/nonexistent/phux.sock")));
            assert_eq!(
                code,
                ExitCode::from(crate::exit_codes::EXIT_USAGE),
                "{event}"
            );
        }
        assert!(event_refusal("command_finished").is_none());
        assert!(event_refusal("no_such_event").is_some());
    }

    #[test]
    fn record_updates_are_waitable_but_never_dispatch_handlers() {
        for name in ["agent_state", "controller_changed", "ports_changed"] {
            assert!(super::super::gate_refusal(&[name.to_owned()], false).is_none());
            assert!(super::super::watch_event_names().contains(&name));
            assert!(event_refusal(name).is_some(), "{name}");
        }
    }

    #[tokio::test]
    async fn an_executable_text_file_without_a_shebang_is_not_run_in_a_shell() {
        let dir = tempfile::tempdir().unwrap();
        let handler = dir.path().join("text-file");
        std::fs::write(&handler, "exit 0\n").unwrap();
        std::fs::set_permissions(&handler, std::fs::Permissions::from_mode(0o700)).unwrap();
        let result = handle(
            &[handler.into_os_string()],
            "{}".into(),
            Duration::from_secs(2),
        )
        .await;
        assert!(result.is_err(), "{result:?}");
    }

    #[tokio::test]
    async fn an_expired_handler_is_a_visible_failure() {
        let result = handle(
            &["/bin/sleep".into(), "30".into()],
            "{}".into(),
            Duration::from_millis(100),
        )
        .await;
        assert!(result.unwrap_err().contains("handler timed out"));
    }
}
