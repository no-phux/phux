use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::resource::cursor::{Cursor, ResumeState};
use phux_client::watch::{WatchItem, WatchOutcome};
use phux_config::socket::default_socket_path;

use crate::commands::{block_on, json_err, parse_selector, resolve_target};

pub(crate) mod on;
mod render;
/// Run `phux watch` as parsed.
pub(crate) fn run(args: crate::commands::WatchArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::WatchArgs {
        session,
        all,
        until,
        timeout,
        after,
        json,
    } = args;
    run_watch(WatchArgs {
        session: session.as_deref(),
        all,
        until: &until,
        timeout: timeout.map(crate::commands::duration::DurationArg::secs_ceil),
        after: after.as_deref(),
        json: json.json,
        socket,
    })
}

#[cfg(test)]
mod tests;

pub(crate) use render::{print_watch_item, watch_item_event};

/// The `event` name emitted for a `phux.agent/v1` record change.
const AGENT_STATE_EVENT: &str = "agent_state";

/// The `event` names this stream emits, and so exactly the words `--until`
/// accepts. The stream carries no `schema_version`, so this vocabulary is its
/// compatibility unit (frozen by ADR-0071): names are only ever added. Keep
/// it sorted and a superset of [`phux_client::watch::EVENT_NAMES`] plus the
/// record items; `unknown` is included because the stream really prints it
/// for an event tag this binary predates.
pub(crate) const WATCH_EVENT_NAMES: &[&str] = &[
    "activation_changed",
    "agent_request",
    AGENT_STATE_EVENT,
    "approval_decided",
    "approval_requested",
    "arrangement_changed",
    "asked",
    "bell",
    "command_finished",
    "command_started",
    "controller_changed",
    "cwd_changed",
    "dirty",
    "document_input",
    "forward_accepted",
    "forward_stopped",
    "idle",
    "input_activity",
    "intake_changed",
    "journal_gap",
    "lease_changed",
    "membership_changed",
    "native_agent_result",
    "open_url",
    "pane_closed",
    "pane_spawned",
    "ports_changed",
    "resource_created",
    "resource_removed",
    "resource_renamed",
    "session_created",
    "session_deleted",
    "session_lifetime_changed",
    "session_project_set",
    "session_renamed",
    "source_gap",
    "terminal_control",
    "title_changed",
    "unknown",
];

/// The names of server-wide events: organization changes, which the server
/// journals with no pane, and forward notices. A pane's subscription never
/// carries them, so `--until` accepts them only with `--all`, and `phux on`
/// (always one pane) does not dispatch them. Sorted; a subset of
/// [`WATCH_EVENT_NAMES`].
pub(crate) const SERVER_EVENT_NAMES: &[&str] = &[
    "activation_changed",
    "arrangement_changed",
    "forward_accepted",
    "forward_stopped",
    "intake_changed",
    "membership_changed",
    "resource_created",
    "resource_removed",
    "resource_renamed",
    "session_created",
    "session_deleted",
    "session_lifetime_changed",
    "session_project_set",
    "session_renamed",
];

/// The `--until` gate names frozen at 1.0. `--until
/// unknown` keeps matching events named later, which printed as `unknown`
/// before they had names.
pub(crate) const FROZEN_GATE_NAMES: &[&str] = &[
    AGENT_STATE_EVENT,
    "asked",
    "bell",
    "command_finished",
    "command_started",
    "dirty",
    "idle",
    "pane_closed",
    "pane_spawned",
    "title_changed",
    "unknown",
];

/// Whether `--until NAME` is satisfied by `item` (see
/// [`FROZEN_GATE_NAMES`]).
pub(crate) fn gate_matches(name: &str, item: &WatchItem) -> bool {
    let event = watch_item_event(item);
    name == event || (name == "unknown" && !FROZEN_GATE_NAMES.contains(&event))
}

/// Why `--until` can never be satisfied, checked before touching the
/// network: a name outside the vocabulary, or a server-wide event on one
/// pane's stream, would otherwise buy the caller a silent wait to the
/// deadline instead of an answer.
fn gate_refusal(until: &[String], all: bool) -> Option<json_err::Refusal> {
    let unknown = until
        .iter()
        .find(|name| !WATCH_EVENT_NAMES.contains(&name.as_str()));
    if let Some(name) = unknown {
        return Some(json_err::Refusal::new(
            json_err::codes::UNKNOWN_EVENT_NAME,
            format!("'{name}' is not an event this stream emits"),
            format!("use one of: {}", WATCH_EVENT_NAMES.join(", ")),
            crate::exit_codes::EXIT_USAGE,
        ));
    }
    if all {
        return None;
    }
    let server_wide = until
        .iter()
        .find(|name| SERVER_EVENT_NAMES.contains(&name.as_str()))?;
    Some(json_err::Refusal::new(
        json_err::codes::USAGE_ERROR,
        format!("'{server_wide}' is a server-wide event that one pane's stream never carries"),
        format!("watch the whole server: `phux watch --all --until {server_wide}`"),
        crate::exit_codes::EXIT_USAGE,
    ))
}

/// Arguments for [`run_watch`], mirroring the clap `Watch` variant.
#[derive(Debug)]
pub(crate) struct WatchArgs<'a> {
    /// Target selector; `None` means the most-recently-focused session.
    pub(crate) session: Option<&'a str>,
    /// `--all`: follow the whole server rather than one pane.
    pub(crate) all: bool,
    /// Event names that satisfy the watch. Empty streams until EOF/Ctrl-C.
    pub(crate) until: &'a [String],
    /// Seconds after which an unsatisfied watch gives up (exit 124).
    pub(crate) timeout: Option<u64>,
    /// `--after CURSOR`: resume from a previous run's journal position.
    pub(crate) after: Option<&'a str>,
    /// Emit NDJSON rather than the compact human form.
    pub(crate) json: bool,
    /// Server socket override.
    pub(crate) socket: Option<PathBuf>,
}

/// `phux watch [TARGET]` — stream a pane's live events and its
/// `phux.agent/v1` record, one line per item, until Ctrl-C, without
/// attaching or resizing; a server that goes away exits 1. `--json` keeps
/// stdout pure NDJSON.
pub(crate) fn run_watch(args: WatchArgs<'_>) -> ExitCode {
    let WatchArgs {
        session,
        all,
        until,
        timeout,
        after,
        json,
        socket,
    } = args;

    if let Some(refusal) = gate_refusal(until, all) {
        return refusal.emit(json);
    }
    let after = match after.map(str::parse::<Cursor>).transpose() {
        Ok(after) => after,
        Err(err) => return crate::commands::resource::invalid_cursor(json, &err),
    };

    let deadline = timeout.map(Duration::from_secs);
    let socket_path = socket.unwrap_or_else(default_socket_path);
    if all {
        return watch_all(&socket_path, until, deadline, after, json);
    }
    let selector = match parse_selector(session, json) {
        Ok(sel) => sel,
        Err(code) => return code,
    };
    block_on(async move {
        // A resumed `@N` needs no live inventory: the replay can reach the
        // events of a pane that has since closed and was not retained.
        let direct = after.is_some().then(|| selector.explicit_id()).flatten();
        let reached = direct.is_none();
        let terminal_id = match direct {
            Some(id) => id,
            None => match resolve_target(&socket_path, &selector, "watch").await {
                Ok(id) => id,
                Err(refusal) => return refusal.emit(json),
            },
        };

        // Race the stream against Ctrl-C (exit 0); the deadline lives in
        // `watch_resumable` so it also covers the connect, which always gets
        // the first-read floor (`--timeout 0` subscribes once, as `wait` reads
        // once). `resume` outlives the stream so every ending reports where to
        // resume.
        let mut resume = ResumeState::new(after);
        // The one stream end that is not a failure: the pane itself closed.
        let pane_closed = std::cell::Cell::new(false);
        let code = {
            let stream = phux_client::watch::watch_resumable(
                &socket_path,
                terminal_id,
                &mut resume,
                deadline,
                |item| {
                    pane_closed.set(pane_closed.get() || watch_item_event(&item) == "pane_closed");
                    print_watch_item(&item, json);
                    // An empty `--until` set is the unbounded stream: nothing
                    // satisfies it, so it never stops early.
                    !until.iter().any(|name| gate_matches(name, &item))
                },
            );
            tokio::pin!(stream);
            tokio::select! {
                result = &mut stream => watch_exit(result, until, deadline, json, &socket_path, Ended {
                    reached,
                    pane_closed: pane_closed.get(),
                }),
                _ = tokio::signal::ctrl_c() => ExitCode::SUCCESS,
            }
        };
        report_cursor(&resume, json);
        code
    })
}

/// `phux watch --all`: the server-wide stream under the same gate,
/// deadline, Ctrl-C and resume-cursor rules as one pane's watch.
fn watch_all(
    socket_path: &Path,
    until: &[String],
    deadline: Option<Duration>,
    after: Option<Cursor>,
    json: bool,
) -> ExitCode {
    block_on(async move {
        let mut resume = ResumeState::new(after);
        let code = {
            let stream = phux_client::watch::watch_fleet_resumable(
                socket_path,
                &mut resume,
                deadline,
                |item| {
                    print_watch_item(&item, json);
                    !until.iter().any(|name| gate_matches(name, &item))
                },
            );
            tokio::pin!(stream);
            tokio::select! {
                result = &mut stream => watch_exit(result, until, deadline, json, socket_path, Ended {
                    reached: false,
                    pane_closed: false,
                }),
                _ = tokio::signal::ctrl_c() => ExitCode::SUCCESS,
            }
        };
        report_cursor(&resume, json);
        code
    })
}

/// What [`watch_exit`] needs to know to tell a server that went away from
/// a stream that ended on purpose.
#[derive(Clone, Copy)]
struct Ended {
    /// A server answered this run before the stream began, so losing it
    /// means it stopped rather than that none was running.
    reached: bool,
    /// The watched pane closed: the one unbounded stream end that is a success.
    pane_closed: bool,
}

/// The exit code for a finished watch (see [`run_watch`] for the mapping).
fn watch_exit(
    result: Result<WatchOutcome, AttachError>,
    until: &[String],
    deadline: Option<Duration>,
    json: bool,
    socket_path: &Path,
    ended: Ended,
) -> ExitCode {
    match result {
        Ok(WatchOutcome::Stopped) => ExitCode::SUCCESS,
        Ok(WatchOutcome::TimedOut) => json_err::Refusal::new(
            json_err::codes::TIMED_OUT,
            format!(
                "watch timed out after {}s{}",
                deadline.map_or(0, |d| d.as_secs()),
                describe_gate(until),
            ),
            "raise `--timeout`, or read the pane with `phux snapshot`",
            crate::exit_codes::EXIT_WAIT_TIMEOUT,
        )
        .emit(json),
        Ok(WatchOutcome::Ended) if until.is_empty() && ended.pane_closed => ExitCode::SUCCESS,
        Ok(WatchOutcome::Ended) if until.is_empty() => json_err::Refusal::new(
            json_err::codes::SERVER_DISCONNECTED,
            "the phux server closed the watch: it stopped or restarted",
            "start it with `phux server --ensure`, then pass the cursor below to `--after` \
             to pick up where this left off",
            crate::exit_codes::EXIT_FAILURE,
        )
        .emit(json),
        Ok(WatchOutcome::Ended) => json_err::Refusal::new(
            json_err::codes::STREAM_ENDED,
            format!(
                "the server closed the event stream before {} arrived",
                gate_alternatives(until),
            ),
            "the pane's session ended or the server exited; \
                 `phux ls` shows what is left",
            crate::exit_codes::EXIT_FAILURE,
        )
        .emit(json),
        Err(err) if ended.reached || !err.is_no_server() => {
            match json_err::Refusal::server_stopped(&err, "watching") {
                Some(stopped) => stopped.emit(json),
                None if matches!(err, AttachError::Io(_)) => {
                    json_err::report_no_server(json, &err, socket_path, "watch")
                }
                None => {
                    error!("watch failed: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Err(err @ AttachError::Io(_)) => {
            json_err::report_no_server(json, &err, socket_path, "watch")
        }
        Err(err) => {
            error!("watch failed: {err}");
            ExitCode::FAILURE
        }
    }
}

/// The `--json` resume line on stderr. Its shape is documented in
/// docs/building.md and checked against it by a test.
pub(crate) fn cursor_json(cursor: Option<&str>, cursor_void: bool) -> serde_json::Value {
    serde_json::json!({ "cursor": cursor, "cursor_void": cursor_void })
}

/// The last stderr line: where to resume with `--after`, as JSON
/// under `--json`. Nothing without an event journal.
fn report_cursor(resume: &ResumeState, json: bool) {
    let cursor = resume.cursor();
    if json {
        if cursor.is_some() || resume.cursor_void() {
            // Resume-cursor JSON is a machine stderr contract, not a diagnostic.
            eprintln!(
                "{}",
                cursor_json(
                    cursor.as_ref().map(ToString::to_string).as_deref(),
                    resume.cursor_void()
                )
            );
        }
        return;
    }
    if resume.cursor_void() {
        warn!(
            "watch: the --after cursor belongs to another server run; \
             streamed live events only"
        );
    }
    if let Some(cursor) = cursor {
        info!("watch cursor {cursor} (resume with --after {cursor})");
    }
}

/// The `--until` names as prose ("asked or idle") for diagnostics.
fn gate_alternatives(until: &[String]) -> String {
    until.join(" or ")
}

/// The trailing clause naming what the watch was waiting for, or the empty
/// string when it was an unbounded stream with no gate.
fn describe_gate(until: &[String]) -> String {
    if until.is_empty() {
        String::new()
    } else {
        format!(" waiting for {}", gate_alternatives(until))
    }
}
