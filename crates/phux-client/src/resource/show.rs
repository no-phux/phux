//! `phux resource show`: one resource's inspection record (inventory entry,
//! process facet, tags, agent record), read on one connection without
//! attaching or subscribing.

use phux_core::process::TerminalProcessState;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::state::Degradation;

mod durable;
pub use durable::show_key_level_on;

/// `schema_version` of the `resource show --json` document.
pub const SHOW_SCHEMA_VERSION: u32 = 1;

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
pub(crate) fn parse_process(json: &str) -> Option<TerminalProcessState> {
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
                phux_protocol::wire::frame::RESOURCE_NOTE_HISTORY_KEY => Some(
                    br#"{"notes":[{"level":"warn","title":"deploy done","at":9,"id":"deploy"}]}"#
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
        assert_eq!(
            doc["notes"],
            json!([{"level": "warn", "title": "deploy done", "at": 9, "id": "deploy"}])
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
        assert!(details.to_json()["notes"].is_null());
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
