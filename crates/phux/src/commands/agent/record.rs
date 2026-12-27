//! `phux agent set` / `clear` — write the structured `phux.agent/v1`
//! record, and the pipelined read-back the detector consumes.
//!
//! The record rides the L3 metadata verbs and is stored opaquely; every
//! consumer reads the same bytes (`docs/agents.md#agent-states`).

use phux_client::agent_meta::AgentRecord;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionSnapshot;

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
