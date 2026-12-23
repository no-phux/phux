//! Fleet subscriptions follow local Terminal spawns and closes.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use phux_protocol::ids::{ResourceId, ResourceKind};
use phux_protocol::wire::frame::{AgentEvent, FrameKind};

use crate::agent_meta::AgentRecord;
use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::state::{StateView, get_state_on_with_interleaved};

use super::metadata::{agent_update, server_record_item, subscribe_records};
use super::{WatchEvent, WatchItem};

/// A server-wide event subscription plus one agent-record subscription per
/// local Terminal. Lifecycle events interleaved with the enumeration are
/// retained and replayed, closing the enumerate/follow race.
#[derive(Debug)]
pub struct FleetSubscription {
    pub(crate) conn: Connection,
    pub(crate) terminals: HashSet<ResourceId>,
    pub(super) pending: VecDeque<FrameKind>,
    last_seen: HashMap<ResourceId, AgentRecord>,
    /// A terminal's subscriptions are being sent. Still set at the next call
    /// when that one was dropped before they were out.
    subscribing: bool,
}

impl FleetSubscription {
    pub(crate) async fn subscribe_terminal(
        &mut self,
        terminal: ResourceId,
    ) -> Result<bool, AttachError> {
        if !terminal.is_local() || !self.terminals.insert(terminal.clone()) {
            return Ok(false);
        }
        self.subscribing = true;
        subscribe_records(&mut self.conn, &terminal).await?;
        self.subscribing = false;
        Ok(true)
    }

    pub(crate) fn remove_terminal(&mut self, terminal: &ResourceId) {
        self.terminals.remove(terminal);
    }

    pub(crate) fn take_pending(&mut self) -> VecDeque<FrameKind> {
        std::mem::take(&mut self.pending)
    }

    /// The next watch item, or `None` when the server closes the stream.
    ///
    /// Dropping this before it is ready loses nothing silently. When that cut
    /// off the subscriptions of a terminal that just started, its event is gone
    /// and a frame may be half sent, so every later call fails and the caller
    /// subscribes afresh, which lists that terminal.
    ///
    /// # Errors
    ///
    /// Returns [`AttachError`] on a transport failure or after such a cut.
    pub async fn recv_item(&mut self) -> Result<Option<WatchItem>, AttachError> {
        if self.subscribing {
            return Err(AttachError::Io(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "following a new pane was cut off; subscribe again",
            )));
        }
        loop {
            let frame = match self.pending.pop_front() {
                Some(frame) => Ok(frame),
                None => self.conn.recv().await,
            };
            match frame {
                Ok(FrameKind::Event {
                    terminal,
                    event,
                    stamp,
                }) => {
                    if let Some((id, spawned)) = event_lifecycle(&event, terminal.as_ref()) {
                        let id = id.clone();
                        if spawned {
                            self.subscribe_terminal(id).await?;
                        } else {
                            self.remove_terminal(&id);
                            self.last_seen.remove(&id);
                        }
                    }
                    return Ok(Some(WatchItem::Event(WatchEvent::from_frame(
                        terminal, event, stamp,
                    ))));
                }
                Ok(FrameKind::MetadataChanged {
                    scope, key, value, ..
                }) => {
                    if let Some(item) = server_record_item(&scope, &key, value.as_deref()) {
                        return Ok(Some(item));
                    }
                    let tracked = |id: &ResourceId| self.terminals.contains(id);
                    if let Some(update) =
                        agent_update(&mut self.last_seen, &scope, &key, value.as_deref(), tracked)
                    {
                        return Ok(Some(WatchItem::AgentState(update)));
                    }
                }
                Ok(_) => {}
                Err(AttachError::Disconnected) => return Ok(None),
                Err(err) => return Err(err),
            }
        }
    }
}

/// `(terminal, spawned)` when `event` spawns or closes a Terminal.
const fn event_lifecycle<'a>(
    event: &AgentEvent,
    terminal: Option<&'a ResourceId>,
) -> Option<(&'a ResourceId, bool)> {
    let Some(terminal) = terminal else {
        return None;
    };
    match event {
        AgentEvent::ResourceSpawned {
            kind: ResourceKind::Terminal,
            ..
        } => Some((terminal, true)),
        AgentEvent::ResourceClosed { .. } => Some((terminal, false)),
        _ => None,
    }
}

const fn lifecycle_change(frame: &FrameKind) -> Option<(&ResourceId, bool)> {
    match frame {
        FrameKind::Event {
            terminal, event, ..
        } => event_lifecycle(event, terminal.as_ref()),
        _ => None,
    }
}

/// Establish a race-free fleet-wide agent-state subscription on one ordered
/// connection: `SUBSCRIBE_EVENTS(Server)`, then `GET_STATE`, then one
/// `SUBSCRIBE_METADATA` per local Terminal.
///
/// # Errors
///
/// Returns [`AttachError`] on connect, enumeration, or subscription failure.
pub async fn subscribe_fleet(socket: &Path) -> Result<FleetSubscription, AttachError> {
    subscribe_fleet_after(socket, None).await
}

/// [`subscribe_fleet`] starting at journal sequence `after_seq`.
///
/// `None` follows live events. A cursor the server has already evicted is
/// answered with `journal_gap` before anything else.
///
/// # Errors
///
/// Returns [`AttachError`] on connect, enumeration, or subscription failure.
pub async fn subscribe_fleet_after(
    socket: &Path,
    after_seq: Option<u64>,
) -> Result<FleetSubscription, AttachError> {
    subscribe_fleet_on(Connection::connect(socket).await?, after_seq).await
}

/// Subscribe to server-wide events, then read the state without dropping
/// events that arrive during enumeration.
///
/// # Errors
///
/// Returns [`AttachError`] if sending the subscription or reading state fails.
pub async fn subscribe_server_on(
    conn: &mut Connection,
    after_seq: Option<u64>,
) -> Result<(StateView, Vec<FrameKind>), AttachError> {
    conn.send(&FrameKind::SubscribeEvents {
        terminal: None,
        after_seq,
    })
    .await?;
    get_state_on_with_interleaved(conn).await
}

/// [`subscribe_fleet_after`] on a connection the caller already opened, so
/// it can plan `after_seq` from that connection's server identity.
pub(super) async fn subscribe_fleet_on(
    mut conn: Connection,
    after_seq: Option<u64>,
) -> Result<FleetSubscription, AttachError> {
    let (view, interleaved) = subscribe_server_on(&mut conn, after_seq).await?;
    let mut terminals: HashSet<ResourceId> = view
        .snapshot()
        .resources
        .iter()
        .filter(|resource| resource.kind == ResourceKind::Terminal && resource.id.is_local())
        .map(|resource| resource.id.clone())
        .collect();
    for frame in &interleaved {
        if let Some((terminal, spawned)) = lifecycle_change(frame) {
            if spawned && terminal.is_local() {
                terminals.insert(terminal.clone());
            } else if !spawned {
                terminals.remove(terminal);
            }
        }
    }
    let mut ordered: Vec<ResourceId> = terminals.iter().cloned().collect();
    ordered.sort();
    for terminal in ordered {
        subscribe_records(&mut conn, &terminal).await?;
    }
    Ok(FleetSubscription {
        conn,
        terminals,
        pending: interleaved.into(),
        last_seen: HashMap::new(),
        subscribing: false,
    })
}

/// Stream a fleet subscription, extending it as local Terminals spawn and
/// pruning closed ones. A clean EOF is `Ok(())`.
pub(super) async fn stream_fleet_items<F>(
    subscription: &mut FleetSubscription,
    mut sink: F,
) -> Result<(), AttachError>
where
    F: FnMut(WatchItem) -> bool,
{
    loop {
        match subscription.recv_item().await? {
            Some(item) => {
                if !sink(item) {
                    return Ok(());
                }
            }
            None => return Ok(()),
        }
    }
}
