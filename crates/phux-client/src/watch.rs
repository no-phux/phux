//! Server-pushed watch stream (ADR-0022): `EVENT` frames plus
//! changes to each Terminal's `phux.agent/v1` record (ADR-0040 / ADR-0046),
//! on one connection that never attaches or resizes a pane.
//!
//! A scoped watch subscribes to one Terminal's events and record; a
//! server-wide watch subscribes to lifecycle events, enumerates local
//! Terminals, and follows spawns/closes to keep the record set current. An
//! additive accelerator of the [`crate::wait`] poll floor.

use std::path::Path;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;

use crate::agent_meta::AgentRecord;
use crate::attach::AttachError;
use crate::attach::connection::Connection;

mod event;
mod event_org;
mod fleet;
mod metadata;
#[cfg(test)]
mod tests;

pub use event::{WatchEvent, event_json};
pub use fleet::{FleetSubscription, subscribe_fleet_after};
pub(crate) use metadata::{ControllerUpdate, PortsUpdate};

use metadata::subscribe_records;

/// One observed change to a Terminal's `phux.agent/v1` record.
///
/// `record` is `None` for a deletion or an unreadable value ("no declared
/// agent"), reported so a waiter learns the agent went away. `previous` is
/// the last record this watch session saw for the Terminal, not server state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentStateUpdate {
    /// The Terminal whose record changed (always `Some` in practice).
    pub terminal: Option<ResourceId>,
    /// The new record, or `None` for a deletion / unreadable value.
    pub record: Option<AgentRecord>,
    /// The record this session last saw for the same Terminal, if any.
    pub previous: Option<AgentRecord>,
}

/// One item on the watch stream, in the order the server pushed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchItem {
    /// An `EVENT` frame.
    Event(WatchEvent),
    /// A `METADATA_CHANGED` frame for the `phux.agent/v1` key.
    AgentState(AgentStateUpdate),
    /// A `METADATA_CHANGED` frame for the `phux.controller/v1` key.
    Controller(ControllerUpdate),
    /// A `METADATA_CHANGED` frame for the `phux.ports/v1` key.
    Ports(PortsUpdate),
}

/// Open a connection and register the watch subscriptions, before reading
/// anything.
///
/// A level read sent next on this same connection is answered
/// after the subscription registers, so no transition between the two is
/// lost (`phux agent wait`, ADR-0076 point 5).
pub async fn subscribe(
    socket: &Path,
    terminal: Option<ResourceId>,
) -> Result<Connection, AttachError> {
    let mut conn = Connection::connect(socket).await?;
    send_subscriptions(&mut conn, terminal, None).await?;
    Ok(conn)
}

/// Register the watch subscriptions on `conn`: events for `terminal` (from
/// journal sequence `after_seq` when resuming), plus its `phux.agent/v1`
/// record.
async fn send_subscriptions(
    conn: &mut Connection,
    terminal: Option<ResourceId>,
    after_seq: Option<u64>,
) -> Result<(), AttachError> {
    conn.send(&FrameKind::SubscribeEvents {
        terminal: terminal.clone(),
        after_seq,
    })
    .await?;
    if let Some(id) = terminal {
        subscribe_records(conn, &id).await?;
    }
    Ok(())
}
