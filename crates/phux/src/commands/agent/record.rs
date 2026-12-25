//! `phux agent set` / `clear` — write the structured `phux.agent/v1`
//! record, and the pipelined read-back the detector consumes.
//!
//! The record rides the L3 metadata verbs and is stored opaquely; every
//! consumer reads the same bytes (`docs/agents.md#agent-states`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::agent::document::{AgentClearDocument, AgentSetDocument};
use phux_client::agent_meta::{
    AgentAttention, AgentMetaState, AgentRecord, MAX_AGENT_RECORD_BYTES,
};
use phux_client::attach::connection::{Answer, Connection};
use phux_config::socket::default_socket_path;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionSnapshot;

use crate::commands::json_err::{self, codes};
use crate::commands::server_target::ServerTarget;
use crate::commands::{partial, resolve_targets, warn_interleaved_degradation};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// `phux agent set [TARGET] --name ... [--kind] [--state] [--attention]
/// [--session] [--json]` — declare the target pane's agent identity by
/// writing the whole `phux.agent/v1` record (last writer wins; no field
/// merges). Exits non-zero unless the read-back confirms the write.
pub(super) fn run_agent_set(
    target: Option<&str>,
    flags: &super::action_flags::SetFlags,
    socket: Option<PathBuf>,
) -> ExitCode {
    let json = flags.json;
    if flags.name.trim().is_empty() {
        return usage_error(json, "agent --name must not be empty");
    }
    let record = AgentRecord {
        name: flags.name.trim().to_owned(),
        kind: flags.kind.clone(),
        state: flags.state.clone().map_or_default(AgentMetaState::from),
        attention: flags.attention.clone().map(AgentAttention::from),
        session: flags.session.clone(),
    };
    let encoded = record.encode().len();
    if encoded > MAX_AGENT_RECORD_BYTES {
        return usage_error(
            json,
            &format!(
                "agent record is {encoded} bytes; the limit is {MAX_AGENT_RECORD_BYTES} \
                 (shorten --name, --kind or --session)"
            ),
        );
    }
    let own = match own_unless_named(target, socket.as_deref(), json) {
        Ok(own) => own,
        Err(code) => return code,
    };
    with_target_pane(
        own.as_deref().or(target),
        socket,
        "agent set",
        None,
        json,
        move |conn, pane| {
            Box::pin(async move {
                // `set_record` reads back: SET_METADATA has no reply frame, so the
                // read-back proves the write landed.
                let (answer, degradation) =
                    phux_client::agent_record::set_record(conn, 100, &pane, &record).await?;
                warn_interleaved_degradation(&degradation);
                Ok(report_outcome(json, Write::Set, &pane, answer))
            })
        },
    )
}

/// `phux agent clear [TARGET] [--json]` — delete the target pane's
/// `phux.agent/v1` record; consumers fall back to OSC-title / screen
/// heuristics. Exits non-zero unless the read-back confirms the delete.
pub(super) fn run_agent_clear(
    target: Option<&str>,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    let own = match own_unless_named(target, socket.as_deref(), json) {
        Ok(own) => own,
        Err(code) => return code,
    };
    with_target_pane(
        own.as_deref().or(target),
        socket,
        "agent clear",
        None,
        json,
        move |conn, pane| {
            Box::pin(async move {
                // Same load-bearing confirmation round-trip as `set`.
                let (answer, degradation) =
                    phux_client::agent_record::clear_record(conn, 100, &pane).await?;
                warn_interleaved_degradation(&degradation);
                Ok(report_outcome(json, Write::Clear, &pane, answer))
            })
        },
    )
}

/// The pane this runs in, for a target that is `.` or left out: a program that
/// declares itself means its own pane, not the one a person looks at. `None`
/// for every other target, and outside every pane.
fn own_unless_named(
    target: Option<&str>,
    socket: Option<&Path>,
    json: bool,
) -> Result<Option<String>, ExitCode> {
    if target.is_some_and(|target| target.trim() != ".") {
        return Ok(None);
    }
    let socket = socket.map_or_else(default_socket_path, Path::to_path_buf);
    crate::environment::default_target_on(&socket)
        .map(|own| own.map(|id| format!("@{id}")))
        .map_err(|refusal| refusal.emit(json))
}

/// Which write a read-back is confirming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Write {
    Set,
    Clear,
}

impl Write {
    const fn action(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Clear => "clear",
        }
    }
}

/// Print the confirmed record, or report a write the read-back could not
/// confirm as `agent_record_unconfirmed` (exit 1).
fn report_outcome(
    json: bool,
    write: Write,
    pane: &ResourceId,
    answer: Answer<Option<AgentRecord>>,
) -> ExitCode {
    let selector = phux_client::selector::format_terminal_id(pane);
    let message = match (write, answer) {
        (Write::Set, Ok(Some(record))) => return print_confirmed(json, pane, Some(&record)),
        (Write::Clear, Ok(None)) => return print_confirmed(json, pane, None),
        (Write::Set, Ok(None)) => format!("agent record for {selector} did not persist"),
        (Write::Clear, Ok(Some(_))) => format!("agent record for {selector} was not cleared"),
        // The server declined the read-back: the write is unknown.
        (_, Err(refusal)) => format!(
            "agent {} on {selector} could not be confirmed: {refusal}",
            write.action()
        ),
    };
    json_err::Refusal::new(
        codes::AGENT_RECORD_UNCONFIRMED,
        message,
        format!(
            "check with `phux agent show {selector}`, then retry; run `phux doctor` if \
                 writes keep failing"
        ),
        EXIT_FAILURE,
    )
    .emit(json)
}

/// The confirmation: the `SELECTOR<TAB>record-json` line, or under `json`
/// the `{schema_version, action, terminal, record}` document the MCP
/// `phux_agent_set` / `phux_agent_clear` tools return.
fn print_confirmed(json: bool, pane: &ResourceId, record: Option<&AgentRecord>) -> ExitCode {
    if !json {
        outln!("{}", render_record(pane, record));
        return ExitCode::SUCCESS;
    }
    let terminal = phux_client::selector::format_terminal_id(pane);
    match record {
        Some(record) => crate::output::json(&AgentSetDocument::new(terminal, record)),
        None => crate::output::json(&AgentClearDocument::new(terminal)),
    }
}

fn usage_error(json: bool, message: &str) -> ExitCode {
    json_err::Refusal::new(
        codes::USAGE_ERROR,
        message,
        "see `phux agent set --help`",
        EXIT_USAGE,
    )
    .emit(json)
}

/// Resolve `target` to exactly one pane (focused-pane fallback, like
/// `agent show`) and run `body` against it on a fresh connection; `body`
/// decides the exit code. Failures before `body` report on `json`'s channel.
/// A `terminal_only` verb refuses a resource of another kind first.
pub(in crate::commands::agent) fn with_target_pane<F>(
    target: Option<&str>,
    socket: Option<PathBuf>,
    verb: &'static str,
    terminal_only: Option<phux_client::read::Verb>,
    json: bool,
    body: F,
) -> ExitCode
where
    F: for<'c> FnOnce(&'c mut Connection, ResourceId) -> TargetBody<'c>,
{
    with_targets(
        target,
        socket,
        verb,
        terminal_only,
        json,
        false,
        move |conn, mut panes| body(conn, panes.remove(0)),
    )
}

/// What a target body returns.
pub(in crate::commands::agent) type TargetBody<'c> = std::pin::Pin<
    Box<dyn Future<Output = Result<ExitCode, phux_client::attach::AttachError>> + 'c>,
>;

/// [`with_target_pane`], with `all` handing `body` every pane the target
/// names (a session, a group, a tag) instead of one. Never empty.
pub(in crate::commands::agent) fn with_targets<F>(
    target: Option<&str>,
    socket: Option<PathBuf>,
    verb: &'static str,
    terminal_only: Option<phux_client::read::Verb>,
    json: bool,
    all: bool,
    body: F,
) -> ExitCode
where
    F: for<'c> FnOnce(&'c mut Connection, Vec<ResourceId>) -> TargetBody<'c>,
{
    let selector = match crate::commands::parse_selector(target, json) {
        Ok(selector) => selector,
        Err(code) => return code,
    };
    let socket_path = socket.unwrap_or_else(default_socket_path);
    super::block_on(async move {
        let mut conn = match ServerTarget::local(&socket_path).connect().await {
            Ok(conn) => conn,
            Err(err) => return json_err::report_no_server(json, &err, &socket_path, verb),
        };
        let (snapshot, degradation) = match phux_client::state::get_state_on(&mut conn).await {
            Ok(view) => view.into_parts(),
            Err(err) => return json_err::report_no_server(json, &err, &socket_path, verb),
        };
        // `%name` resolves to exactly one pane or refuses.
        let candidates = match resolve_targets(&socket_path, &selector, &snapshot).await {
            Ok(candidates) => candidates,
            Err(err) => return crate::commands::report_agent_resolve_error(json, &err, false),
        };
        let panes = if all {
            candidates
        } else if let Some(message) =
            phux_client::selector::ambiguous_tag(&selector, &candidates, &snapshot)
        {
            return crate::commands::ambiguous_target(message).emit(json);
        } else {
            phux_client::selector::pick_target_pane(&candidates, &snapshot.focused_resource)
                .into_iter()
                .collect()
        };
        if panes.is_empty() {
            // A miss under a partial fleet view is unresolved, not absent.
            let miss = phux_client::selector::Miss::new(&selector, &snapshot, degradation);
            return partial::report_target_miss(json, target, &miss);
        }
        for pane in panes.iter().filter(|_| terminal_only.is_some()) {
            let resolved = phux_client::read::Resolved::in_snapshot(&snapshot, pane.clone());
            if let Some(only) = terminal_only
                && let Err(err) = phux_client::read::require_terminal(only, &resolved)
            {
                return crate::commands::read_kind::wrong_kind(json, &err);
            }
        }
        // Resolved, but from a narrower world than the user assumed.
        partial::warn_partial_view(verb, &degradation);
        match body(&mut conn, panes).await {
            Ok(code) => code,
            Err(err) => json_err::report_no_server(json, &err, &socket_path, verb),
        }
    })
}

/// `SELECTOR<TAB>record-json` (or `SELECTOR<TAB>-` for a cleared record) —
/// one line, machine-splittable, mirroring `phux tag`'s confirmation output.
fn render_record(pane: &ResourceId, record: Option<&AgentRecord>) -> String {
    let selector = phux_client::selector::format_terminal_id(pane);
    record.map_or_else(
        || format!("{selector}\t-"),
        |rec| {
            format!(
                "{selector}\t{}",
                String::from_utf8(rec.encode()).unwrap_or_default()
            )
        },
    )
}

/// Fetch the `phux.agent/v1` index — `ResourceId` → decoded record — for
/// every pane in `snapshot`. Best effort: a pane with no valid record is
/// absent, and a transport failure returns what was collected.
pub(crate) async fn fetch_agent_index(
    socket_path: &std::path::Path,
    snapshot: &SessionSnapshot,
) -> std::collections::HashMap<ResourceId, AgentRecord> {
    let mut notices = Vec::new();
    let index = phux_client::agent_record::fetch_index(socket_path, snapshot, &mut notices).await;
    for message in &notices {
        warn!("partial results — {message}");
    }
    index
}

#[cfg(test)]
mod tests {
    use phux_client::attach::connection::Refusal;
    use phux_protocol::wire::frame::ErrorCode;

    use super::*;

    fn record() -> AgentRecord {
        AgentRecord {
            name: "codex".to_owned(),
            kind: None,
            state: AgentMetaState::Working,
            attention: None,
            session: None,
        }
    }

    /// phux-jqlh0.7: a write the read-back cannot confirm exits 1, whether
    /// it did not land or the server refused the read; only a confirmed
    /// write exits 0.
    #[test]
    fn an_unconfirmed_set_or_clear_exits_non_zero() {
        let pane = ResourceId::local(7);
        let refused = || {
            Err(Refusal {
                code: ErrorCode::InvalidCommand,
                message: "no".to_owned(),
            })
        };
        for json in [false, true] {
            let failure = ExitCode::from(EXIT_FAILURE);
            assert_eq!(report_outcome(json, Write::Set, &pane, Ok(None)), failure);
            assert_eq!(report_outcome(json, Write::Set, &pane, refused()), failure);
            assert_eq!(
                report_outcome(json, Write::Clear, &pane, Ok(Some(record()))),
                failure
            );
            assert_eq!(
                report_outcome(json, Write::Clear, &pane, refused()),
                failure
            );
            assert_eq!(
                report_outcome(json, Write::Set, &pane, Ok(Some(record()))),
                ExitCode::SUCCESS
            );
            assert_eq!(
                report_outcome(json, Write::Clear, &pane, Ok(None)),
                ExitCode::SUCCESS
            );
        }
    }

    #[test]
    fn the_json_confirmation_keeps_its_keys_in_order() {
        let record = record();
        assert_eq!(
            serde_json::json!(AgentSetDocument::new("@7".to_owned(), &record)).to_string(),
            r#"{"schema_version":1,"action":"set","terminal":"@7","record":{"name":"codex","state":"working"}}"#
        );
        assert_eq!(
            serde_json::json!(AgentClearDocument::new("@7".to_owned())).to_string(),
            r#"{"schema_version":1,"action":"clear","terminal":"@7","record":null}"#
        );
    }

    #[test]
    fn satellite_set_and_clear_confirmations_use_canonical_selector() {
        let pane = ResourceId::satellite("region/@build", 7);
        assert_eq!(render_record(&pane, None), "region/@build/@7\t-");

        let record = AgentRecord {
            name: "codex".to_owned(),
            kind: None,
            state: AgentMetaState::Working,
            attention: None,
            session: None,
        };
        let rendered = render_record(&pane, Some(&record));
        assert!(rendered.starts_with("region/@build/@7\t{"));
        assert!(rendered.contains("\"name\":\"codex\""));
    }
}
