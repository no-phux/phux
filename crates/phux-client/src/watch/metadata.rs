//! The per-Terminal metadata a watch follows: the `phux.agent/v1` record, the
//! `phux.controller/v1` record (`docs/building.md#who-is-typing`), and the
//! `phux.ports/v1` record (`docs/building.md#which-ports-a-pane-listens-on`).

use std::collections::HashMap;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{FrameKind, RESOURCE_CONTROLLER_KEY, RESOURCE_PORTS_KEY, Scope};
use serde_json::Value;

use super::{AgentStateUpdate, WatchItem};
use crate::agent_meta::{AgentRecord, RESOURCE_AGENT_KEY, parse_agent_record};
use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::ports::{ListeningPort, parse_ports};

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

}
