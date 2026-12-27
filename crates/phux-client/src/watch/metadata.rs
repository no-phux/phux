//! The per-Terminal metadata a watch follows: the `phux.agent/v1` record, the
//! `phux.controller/v1` record (`docs/building.md#who-is-typing`), and the
//! `phux.ports/v1` record (`docs/building.md#which-ports-a-pane-listens-on`).

use std::collections::HashMap;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{FrameKind, RESOURCE_CONTROLLER_KEY, RESOURCE_PORTS_KEY, Scope};
use serde_json::{Value, json};

use super::{AgentStateUpdate, WatchItem};
use crate::agent_meta::{AgentRecord, RESOURCE_AGENT_KEY, parse_agent_record};
use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::ports::{ListeningPort, parse_ports};
use crate::selector::format_terminal_id;

/// The `event` name of a [`ControllerUpdate`] line.
pub(crate) const CONTROLLER_EVENT: &str = "controller_changed";

/// One observed change to a Terminal's `phux.controller/v1` record: the
/// connection that last typed into it changed, or left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerUpdate {
    /// The Terminal whose controller changed.
    pub terminal: ResourceId,
    /// The record as the server wrote it, or `None` once that connection
    /// closed.
    pub controller: Option<Value>,
}

impl ControllerUpdate {
    /// The `controller_changed` line, shared by the CLI and MCP.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "event": CONTROLLER_EVENT,
            "terminal": format_terminal_id(&self.terminal),
            "controller": self.controller,
        })
    }
}

/// The `event` name of a [`PortsUpdate`] line.
pub(crate) const PORTS_EVENT: &str = "ports_changed";

/// One observed change to the TCP ports a Terminal's process tree listens
/// on (its `phux.ports/v1` record).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortsUpdate {
    /// The Terminal whose ports changed.
    pub terminal: ResourceId,
    /// The full list now, or `None` when the record went away or does not
    /// parse.
    pub ports: Option<Vec<ListeningPort>>,
}

impl PortsUpdate {
    /// The `ports_changed` line, shared by the CLI and MCP.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "event": PORTS_EVENT,
            "terminal": format_terminal_id(&self.terminal),
            "ports": self.ports,
        })
    }
}

/// Subscribe `conn` to the records a watch follows for `terminal`.
pub(super) async fn subscribe_records(
    conn: &mut Connection,
    terminal: &ResourceId,
) -> Result<(), AttachError> {
    for key in [
        RESOURCE_AGENT_KEY,
        RESOURCE_CONTROLLER_KEY,
        RESOURCE_PORTS_KEY,
    ] {
        conn.send(&FrameKind::SubscribeMetadata {
            scope: Scope::Resource(terminal.clone()),
            key: key.to_owned(),
        })
        .await?;
    }
    Ok(())
}

/// Fold one `METADATA_CHANGED` into the item for a server-owned Terminal
/// record a watch follows: the controller or the ports.
pub(super) fn server_record_item(
    scope: &Scope,
    key: &str,
    value: Option<&[u8]>,
) -> Option<WatchItem> {
    controller_update(scope, key, value)
        .map(WatchItem::Controller)
        .or_else(|| ports_update(scope, key, value).map(WatchItem::Ports))
}

/// Fold one `METADATA_CHANGED` into a [`PortsUpdate`] when it is a
/// Terminal-scoped `phux.ports/v1` record.
fn ports_update(scope: &Scope, key: &str, value: Option<&[u8]>) -> Option<PortsUpdate> {
    let Scope::Resource(id) = scope else {
        return None;
    };
    (key == RESOURCE_PORTS_KEY).then(|| PortsUpdate {
        terminal: id.clone(),
        ports: value.and_then(parse_ports),
    })
}

/// Fold one `METADATA_CHANGED` into a [`ControllerUpdate`] when it is a
/// Terminal-scoped `phux.controller/v1` record.
fn controller_update(scope: &Scope, key: &str, value: Option<&[u8]>) -> Option<ControllerUpdate> {
    let Scope::Resource(id) = scope else {
        return None;
    };
    (key == RESOURCE_CONTROLLER_KEY).then(|| ControllerUpdate {
        terminal: id.clone(),
        controller: value.and_then(|bytes| serde_json::from_slice(bytes).ok()),
    })
}

/// Fold one `METADATA_CHANGED` into an [`AgentStateUpdate`] when it is a
/// Terminal-scoped `phux.agent/v1` record for a `tracked` Terminal,
/// remembering it in `last_seen` so the next update carries `previous`.
pub(super) fn agent_update(
    last_seen: &mut HashMap<ResourceId, AgentRecord>,
    scope: &Scope,
    key: &str,
    value: Option<&[u8]>,
    tracked: impl FnOnce(&ResourceId) -> bool,
) -> Option<AgentStateUpdate> {
    if key != RESOURCE_AGENT_KEY {
        return None;
    }
    let Scope::Resource(id) = scope else {
        return None;
    };
    if !tracked(id) {
        return None;
    }
    let record = value.and_then(parse_agent_record);
    let previous = match &record {
        Some(new) => last_seen.insert(id.clone(), new.clone()),
        None => last_seen.remove(id),
    };
    Some(AgentStateUpdate {
        terminal: Some(id.clone()),
        record,
        previous,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_record_folds_into_its_line_and_a_delete_into_null() {
        let scope = Scope::Resource(ResourceId::local(7));
        let record =
            br#"{"client":3,"client_name":"phux-mobile","route":"bearer-quic","remote":true}"#;
        let update = controller_update(&scope, RESOURCE_CONTROLLER_KEY, Some(record));
        let line = update.map_or_default(|update| update.to_json());
        assert_eq!(line["event"], "controller_changed");
        assert_eq!(line["terminal"], "@7");
        assert_eq!(line["controller"]["remote"], true);

        let cleared = controller_update(&scope, RESOURCE_CONTROLLER_KEY, None);
        assert_eq!(cleared.map(|update| update.controller), Some(None));
        assert_eq!(
            controller_update(&scope, RESOURCE_AGENT_KEY, Some(record)),
            None
        );
        assert_eq!(
            controller_update(&Scope::Global, RESOURCE_CONTROLLER_KEY, None),
            None
        );
    }

    #[test]
    fn a_ports_record_folds_into_its_line_and_a_delete_into_null() {
        let scope = Scope::Resource(ResourceId::local(3));
        let record = br#"{"ports":[{"port":5173,"address":"127.0.0.1","family":"ipv4","pid":9}]}"#;
        let Some(WatchItem::Ports(update)) =
            server_record_item(&scope, RESOURCE_PORTS_KEY, Some(record))
        else {
            panic!("a ports record is a ports item");
        };
        assert_eq!(
            update.to_json(),
            json!({
                "event": "ports_changed",
                "terminal": "@3",
                "ports": [{"port": 5173, "address": "127.0.0.1", "family": "ipv4", "pid": 9}],
            })
        );
        let Some(WatchItem::Ports(cleared)) = server_record_item(&scope, RESOURCE_PORTS_KEY, None)
        else {
            panic!("a delete is a ports item");
        };
        assert!(cleared.to_json()["ports"].is_null());
        assert_eq!(
            server_record_item(&Scope::Global, RESOURCE_PORTS_KEY, None),
            None
        );
    }
}
