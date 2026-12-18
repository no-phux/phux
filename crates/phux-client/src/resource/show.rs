//! `phux resource show`: one resource's inspection record (inventory entry,
//! process facet, tags, agent record), read on one connection without
//! attaching or subscribing.

use std::path::Path;

use phux_core::process::TerminalProcessState;
use phux_protocol::ids::{ClientId, ResourceId};
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, PaneNotify, RESOURCE_NOTIFY_KEY, RESOURCE_TAGS_KEY, Scope,
};
use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};
use serde_json::{Value, json};

use super::LookupError;
use crate::agent_meta::AgentRecord;
use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::selector::format_terminal_id;
use crate::state::Degradation;

mod durable;
pub(super) use durable::read_key_on;
pub use durable::{list_session, show_key, show_key_level_on, show_key_on};

/// `schema_version` of the `resource show --json` document.
pub const SHOW_SCHEMA_VERSION: u32 = 1;

/// One resource's inspection record.
#[derive(Debug, Clone)]
pub struct ResourceDetails {
    /// The inventory entry.
    pub info: ResourceInfo,
    /// The name of the session whose window holds it, for a Terminal.
    pub session: Option<String>,
    /// The Terminal's process facet; `None` for another kind, or when the
    /// server could not answer `GET_TERMINAL_STATE`.
    pub process: Option<TerminalProcessState>,
    /// Its `phux.tags/v1` tags; `None` when the read was refused.
    pub tags: Option<Vec<String>>,
    /// The Terminal's `phux.notify/v1` mode; `None` for another kind, or
    /// when the read was refused.
    pub notify: Option<PaneNotify>,
    /// The Terminal's declared `phux.agent/v1` record, if any.
    pub agent: Option<AgentRecord>,
    /// OSC 7501 active record and record-id index; absent on older servers.
    pub program_status: Option<Value>,
    /// The `phux.controller/v1` record: the connection that last typed into
    /// the Terminal. `None` when none has, or it has since closed.
    pub controller: Option<Value>,
    /// The `phux.sized-by/v1` record: the connection whose view last sized
    /// the Terminal. `None` when none has, or it has since closed.
    pub sized_by: Option<Value>,
    /// The TCP ports the Terminal's process tree listens on
    /// (`phux.ports/v1`); `None` for another kind, or when the server has no
    /// answer (no sample yet, a platform it cannot ask, an older server).
    pub ports: Option<Vec<crate::ports::ListeningPort>>,
    /// Degradation notices collected along the way.
    pub unreachable: Vec<String>,
}

impl ResourceDetails {
    /// The `resource show --json` document, shared by the CLI and MCP.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let info = &self.info;
        json!({
            "schema_version": SHOW_SCHEMA_VERSION,
            "resource": format_terminal_id(&info.id),
            "kind": super::kind_name(info.kind),
            "parent": info.parent.as_ref().map(format_terminal_id),
            "session": self.session,
            "title": info.title,
            "cwd": info.cwd,
            "lifecycle": super::lifecycle_name(info.lifecycle),
            "exit": info.exit.as_ref().map(super::exit_facet_json),
            "producer": super::producer_name(info),
            "control": info.control.map(phux_protocol::wire::frame::ControlClass::name),
            "input_holder": info.input_holder.map(ClientId::get),
            // ADR-0127: connections watching without input, ascending.
            "viewers": info.viewers.iter().copied().map(ClientId::get).collect::<Vec<_>>(),
            "process": self.process,
            "tags": self.tags,
            "notify": self.notify.map(PaneNotify::as_str),
            "agent": self.agent,
            "program_status": self.program_status,
            "controller": self.controller,
            "sized_by": self.sized_by,
            "ports": self.ports,
            "agent_session": info.agent.as_ref().map(|facet| json!({
                "provider": facet.provider,
                "native_id": facet.native_id,
                "state": facet.state,
            })),
            "unreachable": self.unreachable,
        })
    }
}

/// Read `resource`'s inspection record over a fresh connection.
///
/// # Errors
///
/// [`LookupError::NotFound`] when the resource is not in the inventory, or
/// [`LookupError::Attach`] on a transport failure.
pub async fn show(socket: &Path, resource: &ResourceId) -> Result<ResourceDetails, LookupError> {
    let mut conn = Connection::connect(socket).await?;
    let (info, snapshot, mut unreachable) = super::lookup_on(&mut conn, resource).await?;
    let is_terminal = super::is_terminal(&info);
    let process = if is_terminal {
        terminal_process(&mut conn, resource, &mut unreachable).await?
    } else {
        None
    };
    let tags = read_tags(&mut conn, resource, &mut unreachable).await?;
    let agent = if is_terminal {
        read_agent(&mut conn, resource, &mut unreachable).await?
    } else {
        None
    };
    let notify = if is_terminal {
        read_notify(&mut conn, resource, &mut unreachable).await?
    } else {
        None
    };
    let (program_status, controller, sized_by) = if is_terminal {
        use phux_protocol::wire::frame::{
            RESOURCE_CONTROLLER_KEY, RESOURCE_PROGRAM_STATUS_KEY, RESOURCE_SIZED_BY_KEY,
        };
        (
            read_json(
                &mut conn,
                resource,
                4,
                RESOURCE_PROGRAM_STATUS_KEY,
                &mut unreachable,
            )
            .await?,
            read_json(
                &mut conn,
                resource,
                5,
                RESOURCE_CONTROLLER_KEY,
                &mut unreachable,
            )
            .await?,
            read_json(
                &mut conn,
                resource,
                8,
                RESOURCE_SIZED_BY_KEY,
                &mut unreachable,
            )
            .await?,
        )
    } else {
        (None, None, None)
    };
    let ports = if is_terminal {
        crate::ports::read_ports_on(&mut conn, resource, 7, &mut unreachable).await?
    } else {
        None
    };
    drop(conn);
    Ok(ResourceDetails {
        session: session_name(&snapshot, &info),
        info,
        process,
        tags,
        notify,
        agent,
        program_status,
        controller,
        sized_by,
        ports,
        unreachable,
    })
}

fn session_name(snapshot: &SessionSnapshot, info: &ResourceInfo) -> Option<String> {
    let session = crate::resource::session_of(snapshot, &info.id)?;
    snapshot
        .sessions
        .iter()
        .find(|s| s.id == session)
        .map(|s| s.name.clone())
}

/// Read the Terminal `resource`'s process facet (`GET_TERMINAL_STATE`'s
/// `process`); `None` when the server could not answer.
///
/// # Errors
///
/// A transport failure.
pub async fn terminal_process(
    conn: &mut Connection,
    resource: &ResourceId,
    notices: &mut Vec<String>,
) -> Result<Option<TerminalProcessState>, AttachError> {
    let (result, interleaved) = conn
        .request(
            1,
            Command::GetTerminalState {
                terminal_id: resource.clone(),
                include_scrollback: false,
                max_scrollback_lines: 0,
            },
        )
        .await?
        .into_parts();
    notices.extend_from_slice(Degradation::from_interleaved(&interleaved).notices());
    let CommandResult::OkWith(CommandValue::Json(json)) = result else {
        return Ok(None);
    };
    Ok(parse_process(&json))
}

/// The `process` object of a `GET_TERMINAL_STATE` document, or `None` when
/// it is absent (an older server) or unreadable.
fn parse_process(json: &str) -> Option<TerminalProcessState> {
    // Skip the per-cell grid instead of allocating it for every pane in `ls --process`.
    #[derive(serde::Deserialize)]
    struct Facet {
        process: TerminalProcessState,
    }
    // Serde also accepts structs encoded as arrays; the wire document is an object.
    if !json.trim_start().starts_with('{') {
        return None;
    }
    Some(serde_json::from_str::<Facet>(json).ok()?.process)
}

async fn read_tags(
    conn: &mut Connection,
    resource: &ResourceId,
    notices: &mut Vec<String>,
) -> Result<Option<Vec<String>>, AttachError> {
    let (answer, interleaved) = conn
        .request_metadata(
            2,
            Scope::Resource(resource.clone()),
            RESOURCE_TAGS_KEY.to_owned(),
        )
        .await?
        .into_parts();
    notices.extend_from_slice(Degradation::from_interleaved(&interleaved).notices());
    Ok(match answer {
        Ok(Some(bytes)) => Some(serde_json::from_slice(&bytes).unwrap_or_default()),
        Ok(None) => Some(Vec::new()),
        Err(_) => None,
    })
}

/// The pane's notify mode: absent or unreadable reads `on`.
async fn read_notify(
    conn: &mut Connection,
    resource: &ResourceId,
    notices: &mut Vec<String>,
) -> Result<Option<PaneNotify>, AttachError> {
    let (answer, interleaved) = conn
        .request_metadata(
            6,
            Scope::Resource(resource.clone()),
            RESOURCE_NOTIFY_KEY.to_owned(),
        )
        .await?
        .into_parts();
    notices.extend_from_slice(Degradation::from_interleaved(&interleaved).notices());
    Ok(answer.ok().map(|value| {
        value
            .as_deref()
            .and_then(PaneNotify::decode)
            .unwrap_or_default()
    }))
}

async fn read_agent(
    conn: &mut Connection,
    resource: &ResourceId,
    notices: &mut Vec<String>,
) -> Result<Option<AgentRecord>, AttachError> {
    let (answer, degradation) = crate::agent_record::get_record(conn, resource, 3).await?;
    notices.extend_from_slice(degradation.notices());
    Ok(answer.ok().flatten())
}

/// One server-owned JSON record of `resource`, or `None` when it is absent,
/// refused, or unreadable.
async fn read_json(
    conn: &mut Connection,
    resource: &ResourceId,
    request_id: u32,
    key: &str,
    notices: &mut Vec<String>,
) -> Result<Option<Value>, AttachError> {
    let (answer, interleaved) = conn
        .request_metadata(
            request_id,
            Scope::Resource(resource.clone()),
            key.to_owned(),
        )
        .await?
        .into_parts();
    notices.extend_from_slice(Degradation::from_interleaved(&interleaved).notices());
    Ok(answer
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok()))
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::{ClientId, SessionId, WindowId};
    use phux_protocol::wire::frame::{CloseReason, ResourceLifecycle};
    use phux_protocol::wire::info::{ExitFacet, SessionInfo, WindowInfo};

    use super::*;
    use crate::agent_meta::RESOURCE_AGENT_KEY;
    use crate::testkit::{ScriptSpec, serve_one};

    #[test]
    fn process_requires_an_object_and_a_complete_document() {
        for invalid in [
            r#"[{"cwd":"/wrong"}]"#,
            r#"{"process":{},"cells":["#,
            r#"{"process":null}"#,
        ] {
            assert!(parse_process(invalid).is_none());
        }
    }

    fn fixture() -> SessionSnapshot {
        let session = SessionId::new(1);
        let window = WindowId::new(2);
        SessionSnapshot::new(session, window, ResourceId::local(7))
            .with_sessions(vec![SessionInfo::new(session, "work")])
            .with_windows(vec![WindowInfo::new(window, session, "one")])
            .with_resources(vec![
                ResourceInfo::new(ResourceId::local(7), window, 80, 24)
                    .with_lifecycle(ResourceLifecycle::Exited)
                    .with_exit(Some(
                        ExitFacet::new(10, 20)
                            .with_signal(Some(9))
                            .with_reason(CloseReason::Exited),
                    ))
                    .with_input_holder(Some(ClientId::new(4)))
                    .with_viewers(vec![ClientId::new(5), ClientId::new(6)]),
            ])
    }

    async fn show_against(
        spec: ScriptSpec,
        id: ResourceId,
    ) -> Result<ResourceDetails, LookupError> {
        let dir = tempfile::tempdir().expect("temp dir");
        let (socket, server) = serve_one(dir.path(), spec);
        let result = show(&socket, &id).await;
        server.await.expect("scripted server");
        result
    }

    #[tokio::test]
    async fn resource_show_reads_lifecycle_process_tags_and_agent() {
        let spec = ScriptSpec::new()
            .state(fixture())
            .terminal_state(&json!({
                "schema_version": 1,
                "cells": [{"row": 0, "col": 0, "text": "λ", "width": 2, "selected": false}],
                "process": {
                    "child": { "pid": 42, "start_ms": 7 },
                    "foreground": null,
                    "cwd": "/repo",
                    "prompt": { "state": "unknown", "last_exit_code": null },
                    "exit": { "status": null, "signal": 9, "reason": "exited", "exited_at_ms": 10 }
                }
            }))
            .metadata(|_, key| match key {
                RESOURCE_TAGS_KEY => Some(br#"["build"]"#.to_vec()),
                RESOURCE_NOTIFY_KEY => Some(b"off".to_vec()),
                RESOURCE_AGENT_KEY => Some(br#"{"name":"reviewer","state":"idle"}"#.to_vec()),
                phux_protocol::wire::frame::RESOURCE_CONTROLLER_KEY => {
                    Some(br#"{"client":4,"remote":true}"#.to_vec())
                }
                phux_protocol::wire::frame::RESOURCE_SIZED_BY_KEY => {
                    Some(br#"{"client":5,"platform":"ios"}"#.to_vec())
                }
                crate::ports::RESOURCE_PORTS_KEY => Some(
                    br#"{"ports":[{"port":5173,"address":"127.0.0.1","family":"ipv4","pid":43}]}"#
                        .to_vec(),
                ),
                _ => None,
            });
        let details = show_against(spec, ResourceId::local(7))
            .await
            .expect("show");
        let doc = details.to_json();
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["resource"], "@7");
        assert_eq!(doc["kind"], "terminal");
        assert_eq!(doc["session"], "work");
        assert_eq!(doc["lifecycle"], "exited");
        assert_eq!(doc["exit"]["signal"], 9);
        assert_eq!(doc["exit"]["reason"], "exited");
        assert_eq!(doc["exit"]["retained_until_ms"], 20);
        assert_eq!(doc["input_holder"], 4);
        assert_eq!(doc["viewers"], json!([5, 6]));
        assert_eq!(doc["process"]["child"]["pid"], 42);
        assert_eq!(doc["process"]["cwd"], "/repo");
        assert_eq!(doc["tags"], json!(["build"]));
        assert_eq!(doc["notify"], "off");
        assert_eq!(doc["agent"]["name"], "reviewer");
        assert_eq!(doc["controller"]["remote"], true);
        assert_eq!(doc["sized_by"]["platform"], "ios");
        assert_eq!(
            doc["ports"],
            json!([{"port": 5173, "address": "127.0.0.1", "family": "ipv4", "pid": 43}])
        );
        assert!(doc["agent_session"].is_null());
    }

    #[tokio::test]
    async fn an_older_server_without_a_process_facet_reads_as_null() {
        let spec = ScriptSpec::new().state(fixture());
        let details = show_against(spec, ResourceId::local(7))
            .await
            .expect("show");
        assert!(details.process.is_none());
        assert!(details.to_json()["process"].is_null());
        assert_eq!(details.to_json()["tags"], json!([]));
        assert!(
            details.to_json()["ports"].is_null(),
            "no record is no answer"
        );
    }

    #[tokio::test]
    async fn an_absent_resource_is_not_found() {
        let spec = ScriptSpec::new().state(fixture());
        let err = show_against(spec, ResourceId::local(99))
            .await
            .expect_err("absent");
        assert!(matches!(err, LookupError::NotFound { .. }), "{err:?}");
        assert_eq!(err.to_string(), "no such resource: @99");
    }
}
