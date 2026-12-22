//! `phux agent session open|close`, `phux agent emit`, `phux agent log`:
//! the CLI over the `AgentSession` resource
//! (`docs/agents.md#agents-without-an-integration`).
//!
//! Thin surfaces over [`phux_client::agent_session`], gated on the server's
//! `RESOURCE_KINDS` bit. `open` takes the parent pane; `close`, `emit`, and
//! `log` take the session (its own id, a pane's unique live child, or
//! `%name`).
//!
//! Exit codes: `open` and `close` spend `3` on a miss against a partial
//! fleet view, as `set`/`clear` do; `emit` and `log` keep `1` for a miss.
//! Every refusal with nothing written or read is `2`.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::agent::document::{
    AgentEmitDocument, AgentLogDocument, AgentSessionCloseDocument, AgentSessionOpenDocument, V1,
};
use phux_client::agent_session::{
    self, AgentEventRecord, AgentSessionError, EmitRecord, LogEnd, LogOptions,
};
use phux_client::attach::connection::Connection;
use phux_client::resource;
use phux_client::selector::{AgentResolveError, Selector};
use phux_client::state::Degradation;
use phux_config::socket::default_socket_path;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionSnapshot;

use super::run_command;
use crate::commands::{json_err, parse_selector, partial, report_agent_resolve_error};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

mod report;
use report::{read_data, report_session_error};

/// `phux agent session <open|close>`.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum SessionAction {
    /// Open an agent session bound to a pane
    ///
    /// Spawns an `AgentSession` resource whose parent is the pane
    /// TARGET resolves to: the event log the agent's harness appends to
    /// with `phux agent emit` and `phux agent log` reads. Closing the pane
    /// closes the session; closing the session never touches the pane. The
    /// server does not deduplicate: a pane that already has a live session
    /// gets a second one. Refused with `unsupported_server` on a server
    /// that does not advertise `RESOURCE_KINDS`.
    Open {
        /// The parent pane: a selector resolving to one pane (`@N`,
        /// `%name`, `session:tab.pane`).
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Agent provider slug, e.g. `claude`.
        #[usage(long, value_name = "P")]
        provider: String,
        /// The provider's own opaque session id, when it has one.
        #[usage(long, value_name = "ID")]
        native_id: Option<String>,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
    /// Close a pane's agent session; the pane is untouched
    ///
    /// TARGET is the session (`@N`), the pane hosting it, or `%name`.
    /// Prints `@N<TAB>closed`.
    Close {
        /// The session: its resource id, the pane hosting it, or `%name`.
        #[usage(complete = crate::commands::completers::targets)]
        target: String,
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
    },
}

/// `phux agent session open TARGET --provider P [--native-id ID] [--json]`.
pub(super) fn run_session_open(
    target: &str,
    provider: &str,
    native_id: Option<&str>,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    if provider.trim().is_empty() {
        return json_err::Refusal::new(
            json_err::codes::RECORD_INVALID,
            "--provider must not be empty",
            "name the harness, e.g. `--provider claude`",
            EXIT_USAGE,
        )
        .emit(json);
    }
    let verb = "agent session open";
    let open = async |mut scope: Scope, parent: ResourceId, socket_path: &Path| {
        let outcome = agent_session::open(&mut scope.conn, &parent, provider, native_id).await;
        drop(scope);
        match outcome {
            Ok(opened) => {
                let resource = phux_client::selector::format_terminal_id(&opened.resource);
                if json {
                    crate::output::json(&AgentSessionOpenDocument {
                        schema_version: V1,
                        resource,
                        parent: phux_client::selector::format_terminal_id(&opened.parent),
                        provider: provider.to_owned(),
                        native_id: native_id.map(str::to_owned),
                    })
                } else {
                    outln!("{resource}");
                    ExitCode::SUCCESS
                }
            }
            Err(err) => report_session_error(json, &err, socket_path, verb),
        }
    };
    with_scope(target, verb, Bind::Parent, json, socket, open)
}

/// `phux agent session close TARGET [--json]`.
pub(super) fn run_session_close(target: &str, json: bool, socket: Option<PathBuf>) -> ExitCode {
    let verb = "agent session close";
    let close = async |mut scope: Scope, session: ResourceId, socket_path: &Path| {
        let outcome = agent_session::close(&mut scope.conn, &session).await;
        drop(scope);
        match outcome {
            Ok(()) => {
                let resource = phux_client::selector::format_terminal_id(&session);
                if json {
                    crate::output::json(&AgentSessionCloseDocument {
                        schema_version: V1,
                        resource,
                        closed: true,
                    })
                } else {
                    outln!("{resource}\tclosed");
                    ExitCode::SUCCESS
                }
            }
            Err(err) => report_session_error(json, &err, socket_path, verb),
        }
    };
    with_scope(target, verb, Bind::Session, json, socket, close)
}

/// `phux agent emit TARGET --type T [--data JSON | -] [--json]`.
pub(super) fn run_emit(
    target: &str,
    flags: &super::action_flags::EmitFlags,
    socket: Option<PathBuf>,
) -> ExitCode {
    let json = flags.json;
    let record =
        read_data(flags.data.as_deref()).and_then(|data| EmitRecord::new(&flags.event_type, data));
    let record = match record {
        Ok(record) => record,
        Err(err) => return report_session_error(json, &err, Path::new(""), "agent emit"),
    };
    let verb = "agent emit";
    let emit = async |mut scope: Scope, session: ResourceId, socket_path: &Path| {
        let outcome =
            agent_session::emit(&mut scope.conn, &session, std::slice::from_ref(&record)).await;
        drop(scope);
        match outcome {
            Ok(emitted) => {
                if json {
                    crate::output::json(&AgentEmitDocument {
                        schema_version: V1,
                        resource: phux_client::selector::format_terminal_id(&session),
                        seq: emitted.seq,
                        ts_ms: emitted.ts_ms,
                        kind: record.kind().to_owned(),
                    })
                } else {
                    ExitCode::SUCCESS
                }
            }
            Err(err) => report_session_error(json, &err, socket_path, verb),
        }
    };
    with_scope(target, verb, Bind::SessionKeepingStatus, json, socket, emit)
}

/// `phux agent log TARGET [--follow] [--tail N] [--json]`.
pub(super) fn run_log(
    target: &str,
    flags: &super::action_flags::LogFlags,
    socket: Option<PathBuf>,
) -> ExitCode {
    let super::action_flags::LogFlags { follow, tail, json } = *flags;
    let verb = "agent log";
    let log = async |mut scope: Scope, session: ResourceId, socket_path: &Path| {
        let info = resource::find(&scope.snapshot, &session).cloned();
        let options = LogOptions { follow, tail };

        // Envelope mode buffers the retained records; the two streaming
        // modes print each record as it arrives.
        let mut buffered: Vec<AgentEventRecord> = Vec::new();
        let outcome = {
            let sink = |record: AgentEventRecord| {
                if json && !follow {
                    buffered.push(record);
                } else if json {
                    match serde_json::to_string(&record) {
                        Ok(line) => outln!("{line}"),
                        Err(err) => error!("could not render record: {err}"),
                    }
                } else {
                    outln!(
                        "{}\t{}\t{}\t{}",
                        record.seq,
                        record.ts_ms,
                        record.kind,
                        serde_json::to_string(&record.data).unwrap_or_default()
                    );
                }
                true
            };
            let read = agent_session::log(&mut scope.conn, &session, options, sink);
            // Ctrl-C is a clean stop, the `watch` contract.
            tokio::select! {
                outcome = read => outcome,
                _ = tokio::signal::ctrl_c() => return ExitCode::SUCCESS,
            }
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(err) => return report_session_error(json, &err, socket_path, verb),
        };
        drop(scope);
        if json && !follow {
            let facet = info.as_ref().and_then(|info| info.agent.as_ref());
            return crate::output::json(&AgentLogDocument {
                schema_version: V1,
                resource: phux_client::selector::format_terminal_id(&session),
                parent: info
                    .as_ref()
                    .and_then(|info| info.parent.as_ref())
                    .map(phux_client::selector::format_terminal_id),
                provider: facet.map(|facet| facet.provider.clone()),
                native_id: facet.and_then(|facet| facet.native_id.clone()),
                records: buffered,
            });
        }
        match outcome.end {
            LogEnd::Retained | LogEnd::SessionClosed | LogEnd::Stopped => ExitCode::SUCCESS,
            LogEnd::Disconnected => {
                error!("server closed the connection while following {target}");
                ExitCode::from(EXIT_FAILURE)
            }
            LogEnd::RecordsLost {
                after_seq,
                next_seq,
            } => {
                error!(
                    "{target} evicted records {}..{next_seq} before this follower read them; \
                     rerun to read what is retained",
                    after_seq.saturating_add(1)
                );
                ExitCode::from(EXIT_FAILURE)
            }
        }
    };
    with_scope(target, verb, Bind::SessionKeepingStatus, json, socket, log)
}

/// `open` binds a parent Terminal; the other verbs bind an `AgentSession`.
#[derive(Clone, Copy)]
enum Bind {
    Parent,
    Session,
    /// `emit` and `log` retain exit 1 even when the fleet view is partial.
    SessionKeepingStatus,
}

fn with_scope(
    target: &str,
    verb: &str,
    bind: Bind,
    json: bool,
    socket: Option<PathBuf>,
    action: impl AsyncFnOnce(Scope, ResourceId, &Path) -> ExitCode,
) -> ExitCode {
    let selector = match parse_selector(Some(target), json) {
        Ok(selector) => selector,
        Err(code) => return code,
    };
    let socket = socket.unwrap_or_else(default_socket_path);
    run_command(async {
        let scope = Scope::connect(&socket, verb, json).await?;
        let id = scope
            .resolve(&socket, &selector, target, verb, json, bind)
            .await?;
        Ok(action(scope, id, &socket).await)
    })
}

/// One connection, gated, plus the snapshot every session verb resolves
/// against.
struct Scope {
    conn: Connection,
    snapshot: SessionSnapshot,
    degradation: Degradation,
}

impl Scope {
    /// Connect, then take the snapshot on the same connection.
    async fn connect(socket_path: &Path, verb: &str, json: bool) -> Result<Self, ExitCode> {
        let mut conn = Connection::connect(socket_path)
            .await
            .map_err(|err| json_err::report_no_server(json, &err, socket_path, verb))?;
        let (snapshot, degradation) = phux_client::state::get_state_on(&mut conn)
            .await
            .map_err(|err| json_err::report_no_server(json, &err, socket_path, verb))?
            .into_parts();
        Ok(Self {
            conn,
            snapshot,
            degradation,
        })
    }

    /// The resource a non-`%name` selector picks, of any kind, or the
    /// refusal for a `#tag` matching several. Callers branch `%name` first,
    /// since a session verb needs the resolved session too.
    async fn pick(
        &self,
        socket_path: &Path,
        selector: &Selector,
    ) -> Result<Option<ResourceId>, crate::commands::json_err::Refusal> {
        let resolved =
            phux_client::state::resolve_targets(socket_path, selector, &self.snapshot).await;
        let candidates = match resolved {
            Ok(candidates) => candidates,
            // Nothing was looked up, so nothing is known to be missing.
            Err(err @ AgentResolveError::LayoutUnread { .. }) => {
                return Err(crate::commands::agent_refusal(&err, false));
            }
            Err(_) => return Ok(None),
        };
        if let Some(message) =
            phux_client::selector::ambiguous_tag(selector, &candidates, &self.snapshot)
        {
            return Err(crate::commands::ambiguous_target(message));
        }
        Ok(phux_client::selector::pick_target_pane(
            &candidates,
            &self.snapshot.focused_resource,
        ))
    }

    async fn resolve(
        &self,
        socket_path: &Path,
        selector: &Selector,
        target: &str,
        verb: &str,
        json: bool,
        bind: Bind,
    ) -> Result<ResourceId, ExitCode> {
        let keep_status = matches!(bind, Bind::SessionKeepingStatus);
        let bound = if let Selector::Agent(name) = selector {
            let resolved =
                phux_client::state::resolve_agent_target(socket_path, name, &self.snapshot, false)
                    .await
                    .map_err(|err| report_agent_resolve_error(json, &err, keep_status))?;
            match bind {
                Bind::Parent => self.parent(resolved.terminal),
                _ => resolved.session.ok_or(AgentSessionError::NoSession {
                    terminal: resolved.terminal,
                }),
            }
        } else {
            let picked = self
                .pick(socket_path, selector)
                .await
                .map_err(|refusal| refusal.emit(json))?;
            let picked = picked.ok_or_else(|| {
                let degraded_status = if keep_status {
                    EXIT_FAILURE
                } else {
                    partial::EXIT_PARTIAL_VIEW
                };
                partial::target_miss(Some(target), &self.degradation, degraded_status).emit(json)
            })?;
            match bind {
                Bind::Parent => self.parent(picked),
                _ => resource::agent_session_of(&self.snapshot, &picked),
            }
        };
        partial::warn_partial_view(verb, &self.degradation);
        bound.map_err(|err| report_session_error(json, &err, socket_path, verb))
    }

    fn parent(&self, picked: ResourceId) -> Result<ResourceId, AgentSessionError> {
        match resource::find(&self.snapshot, &picked) {
            Some(info) if !resource::is_terminal(info) => Err(AgentSessionError::WrongKind {
                resource: picked,
                expected: resource::TERMINAL,
                actual: resource::kind_name(info.kind).to_owned(),
            }),
            _ => Ok(picked),
        }
    }
}

#[cfg(test)]
mod tests;
