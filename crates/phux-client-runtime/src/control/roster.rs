//! Level-state recovery after lossy event delivery: subscribe before reading,
//! and fence unversioned snapshots by live delivery. Explicit gaps trigger
//! recovery; a numeric jump in a filtered event stream does not. The recovered
//! Terminal-scoped keys are the agent declaration, the asked flag, the pane
//! occupant, the parent, the unseen mark, and followed listening ports.

use phux_protocol::caps::Layer;
use phux_protocol::wire::frame::{PaneNotify, PaneUnseen, Scope, decode_pane_parent};

use super::{
    AgentEvent, CommandResult, CommandValue, ControlError, ControlPlane, ErrorCode, Event,
    FrameKind, HashMap, HashSet, ResourceId,
};

mod key;

use key::RosterKey;

#[derive(Debug, Default)]
pub(super) struct RosterRecovery {
    pub topology: Option<(u32, bool)>,
    /// Terminals whose subscription and level read this connection has
    /// already issued. An inventory refresh reads only terminals new to it.
    subscribed: HashSet<ResourceId>,
    /// Re-read every inventoried declaration at the next inventory.
    resync: bool,
    /// Terminals the grant inventories but may not observe: their reads are
    /// refused with `PERMISSION_DENIED`, a stable answer for the connection.
    denied: HashSet<ResourceId>,
    reads: HashMap<u32, MetadataRead>,
    /// Titles and cwds that changed while the topology read was in flight,
    /// laid over its reply. Fencing the read on these instead would starve
    /// the inventory while any pane's title animates.
    relabels: HashMap<ResourceId, Relabel>,
    /// Terminals whose `phux.ports/v1` a consumer asked to follow
    /// ([`ControlPlane::follow_ports`]), each with whether an inventory has
    /// listed it yet.
    followed_ports: HashMap<ResourceId, bool>,
}

impl RosterRecovery {
    /// Whether the roster subscribes `terminal_id` to `key`: what a hub
    /// serves for a satellite pane, and the ports only once followed.
    fn observes(&self, terminal_id: &ResourceId, key: RosterKey) -> bool {
        if !terminal_id.is_local() && !key.federates() {
            return false;
        }
        key != RosterKey::Ports || self.followed_ports.contains_key(terminal_id)
    }
}

/// A pane's labels newer than the in-flight topology read.
#[derive(Debug, Default)]
pub(super) struct Relabel {
    pub title: Option<String>,
    pub cwd: Option<String>,
}

#[derive(Debug)]
struct MetadataRead {
    terminal_id: ResourceId,
    key: RosterKey,
    superseded: bool,
    repeat: bool,
}

impl ControlPlane {
    /// One read in flight, plus one dirty bit, regardless of gap burst size.
    pub(super) fn recover_roster(&mut self) {
        if !self.options.automatic_lifecycle {
            return;
        }
        self.fence_topology_read();
        for read in self.roster.reads.values_mut() {
            read.superseded = true;
            // Wait for the recovered inventory before reading its declarations.
            read.repeat = false;
        }
        self.roster.resync = true;
        self.queue_refresh_topology();
        self.rewatch_global_metadata(false);
    }

    /// The server ended this attachment, and with it every metadata
    /// subscription (docs/protocol.md). The next inventory subscribes afresh.
    pub(super) fn forget_roster_subscriptions(&mut self) {
        self.roster.subscribed.clear();
    }

    pub(super) fn observe_roster_event(&mut self, event: &AgentEvent) {
        if !self.options.automatic_lifecycle {
            return;
        }
        match event {
            AgentEvent::JournalGap { .. } | AgentEvent::SourceGap { .. } => self.recover_roster(),
            // An empty session has no RESOURCE_CLOSED to drive inventory
            // recovery. The organization replica drops its record, but the
            // topology's session list still needs a fresh server snapshot.
            AgentEvent::ResourceSpawned { .. } | AgentEvent::SessionDeleted { .. } => {
                self.fence_topology_read();
                self.queue_refresh_topology();
            }
            AgentEvent::ResourceClosed { .. } => self.fence_topology_read(),
            _ => {}
        }
    }

    pub(super) const fn fence_topology_read(&mut self) {
        if let Some((_, stale)) = &mut self.roster.topology {
            *stale = true;
        }
    }

    /// Where to record a label change the in-flight topology read may
    /// predate; `None` when no read is in flight.
    pub(super) fn relabel_in_flight(&mut self, terminal_id: &ResourceId) -> Option<&mut Relabel> {
        self.roster.topology?;
        Some(self.roster.relabels.entry(terminal_id.clone()).or_default())
    }

    pub(super) fn resolve_topology_read(
        &mut self,
        result: CommandResult,
    ) -> Result<(), ControlError> {
        let stale = self.roster.topology.take().is_some_and(|(_, stale)| stale);
        let relabels = std::mem::take(&mut self.roster.relabels);
        if stale {
            self.queue_refresh_topology();
        } else if let CommandResult::OkWith(CommandValue::State(snapshot)) = result {
            self.apply_topology_refresh(&snapshot)?;
            self.overlay_relabels(relabels);
        }
        Ok(())
    }

    fn overlay_relabels(&mut self, relabels: HashMap<ResourceId, Relabel>) {
        let Some(topology) = self.topology.as_mut() else {
            return;
        };
        for (terminal_id, relabel) in relabels {
            if let Some(title) = &relabel.title {
                topology.retitle(&terminal_id, title);
            }
            let Some(pane) = topology.pane_mut(&terminal_id) else {
                continue;
            };
            if relabel.cwd.is_some() {
                pane.cwd = relabel.cwd;
            }
        }
    }

    pub(super) fn sync_agent_metadata(&mut self) {
        if !self.options.automatic_lifecycle {
            return;
        }
        if !self
            .server
            .as_ref()
            .is_some_and(|server| server.layers.contains(Layer::L3))
        {
            return;
        }
        let terminals: Vec<_> = self
            .topology
            .iter()
            .flat_map(|topology| &topology.panes)
            .map(|pane| pane.terminal_id.clone())
            .collect();
        let resync = std::mem::take(&mut self.roster.resync);
        // There is no unsubscribe frame. The server tears these down on detach;
        // keep only live inventory locally and tolerate an idempotent resubscribe.
        self.roster.subscribed.retain(|id| terminals.contains(id));
        // A followed pane an inventory listed and no longer lists left without
        // a close (a server restart), and its id may name another pane later.
        // One not listed yet (followed straight after its spawn) is kept.
        self.roster.followed_ports.retain(|id, listed| {
            let present = terminals.contains(id);
            *listed |= present;
            present || !*listed
        });
        for terminal_id in terminals {
            if self.roster.denied.contains(&terminal_id) {
                continue;
            }
            // A live subscription already delivers every later change, so a
            // plain inventory refresh leaves a known terminal alone. Recovery
            // re-reads them all, since the loss may have hidden a change.
            if !self.roster.subscribed.insert(terminal_id.clone()) && !resync {
                continue;
            }
            let keys: Vec<RosterKey> = RosterKey::ALL
                .into_iter()
                .filter(|key| self.roster.observes(&terminal_id, *key))
                .collect();
            for key in keys {
                self.subscribe_roster_key(&terminal_id, key);
            }
        }
    }

    /// Subscribe to and read one key of `terminal_id`.
    fn subscribe_roster_key(&mut self, terminal_id: &ResourceId, key: RosterKey) {
        self.queue_frame(&FrameKind::SubscribeMetadata {
            scope: Scope::Resource(terminal_id.clone()),
            key: key.wire().to_owned(),
        });
        self.read_agent_metadata(terminal_id.clone(), key);
    }

    /// Start following `terminal_id`'s listening ports (`phux.ports/v1`):
    /// [`ControlPlane::listening_ports`] and [`Event::PortsChanged`] answer
    /// for it from the next read on, across reconnects, until it closes or
    /// an inventory that listed it stops listing it.
    ///
    /// Opt-in because each followed pane holds one more of the connection's
    /// bounded metadata subscriptions; follow the panes a consumer shows or
    /// forwards, not the whole fleet. A satellite pane's ports stay on its
    /// own server and are never followed through a hub.
    pub fn follow_ports(&mut self, terminal_id: &ResourceId) {
        if self.roster.followed_ports.contains_key(terminal_id) {
            return;
        }
        let listed = self.roster.subscribed.contains(terminal_id);
        self.roster
            .followed_ports
            .insert(terminal_id.clone(), listed);
        // An inventoried terminal is already past its subscription pass.
        if self.roster.subscribed.contains(terminal_id)
            && self.roster.observes(terminal_id, RosterKey::Ports)
        {
            self.subscribe_roster_key(terminal_id, RosterKey::Ports);
        }
    }

    /// Stop following `terminal_id`'s listening ports: its descriptor's
    /// ports read `None` again, and no later change is read or announced.
    /// The wire has no unsubscribe, so the server holds the subscription
    /// until this connection detaches; a reconnect does not renew it.
    pub fn unfollow_ports(&mut self, terminal_id: &ResourceId) {
        if self.roster.followed_ports.remove(terminal_id).is_none() {
            return;
        }
        if let Some(pane) =
            (self.topology.as_mut()).and_then(|topology| topology.pane_mut(terminal_id))
        {
            pane.ports = None;
        }
    }

    fn read_agent_metadata(&mut self, terminal_id: ResourceId, key: RosterKey) {
        if let Some(read) = self
            .roster
            .reads
            .values_mut()
            .find(|read| read.terminal_id == terminal_id && read.key == key)
        {
            read.superseded = true;
            read.repeat = true;
            return;
        }
        let request_id = self.next_request_id();
        self.roster.reads.insert(
            request_id,
            MetadataRead {
                terminal_id: terminal_id.clone(),
                key,
                superseded: false,
                repeat: false,
            },
        );
        self.queue_frame(&FrameKind::GetMetadata {
            request_id,
            scope: Scope::Resource(terminal_id),
            key: key.wire().to_owned(),
        });
    }

    /// Publish one key's current value as its event.
    fn publish_roster_value(
        &mut self,
        terminal_id: ResourceId,
        key: RosterKey,
        value: Option<Vec<u8>>,
        live: bool,
    ) {
        let event = match key {
            RosterKey::Parent => {
                let Some(pane) =
                    (self.topology.as_mut()).and_then(|topology| topology.pane_mut(&terminal_id))
                else {
                    return;
                };
                pane.parent = value
                    .as_deref()
                    .and_then(decode_pane_parent)
                    .map(ResourceId::local);
                Event::TopologyChanged
            }
            RosterKey::Unseen => {
                let Some(pane) =
                    (self.topology.as_mut()).and_then(|topology| topology.pane_mut(&terminal_id))
                else {
                    return;
                };
                pane.unseen = value.as_deref().and_then(PaneUnseen::decode);
                Event::TopologyChanged
            }
            RosterKey::Ports => {
                let ports = value
                    .and_then(|bytes| {
                        serde_json::from_slice::<phux_core::process::PortsRecord>(&bytes).ok()
                    })
                    .map(|record| record.ports);
                if let Some(pane) =
                    (self.topology.as_mut()).and_then(|topology| topology.pane_mut(&terminal_id))
                {
                    pane.ports.clone_from(&ports);
                }
                Event::PortsChanged { terminal_id, ports }
            }
            RosterKey::Note => Event::Note {
                terminal_id,
                note: value
                    .as_deref()
                    .and_then(phux_client_core::note::parse_note),
                live,
            },
            RosterKey::Notify => Event::NotifyMode {
                terminal_id,
                mode: value
                    .as_deref()
                    .and_then(PaneNotify::decode)
                    .unwrap_or_default(),
            },
            RosterKey::Agent => Event::AgentMetadata { terminal_id, value },
            RosterKey::Asked => {
                // The server writes `1` while a question is pending and deletes
                // the key when none is. Any present value reads as asked, so an
                // unexpected byte can never retract a question.
                let asked = value.is_some();
                if !asked {
                    self.live_asks.remove(&terminal_id);
                } else if !live || !self.live_asks.contains_key(&terminal_id) {
                    // A read (a connect or reconnect) may find a question that
                    // replaced the one held while this connection was away.
                    self.read_current_question(&terminal_id);
                }
                Event::AgentAskedState { terminal_id, asked }
            }
            RosterKey::Occupant => {
                let record = value
                    .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
                let field = |key: &str| record.as_ref().map(|record| &record[key]);
                let foreground = field("foreground")
                    .and_then(serde_json::Value::as_str)
                    .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
                    .map(str::to_owned);
                // The asker is gone once the pane's own shell has the
                // foreground, unless the shell reads a line (`phux ask … &&
                // read x`): `PaneOccupantRecord::asker_gone`.
                let flag = |key| field(key).and_then(serde_json::Value::as_bool) == Some(true);
                if flag("is_pane_shell") && !flag("line_mode") {
                    self.pane_shells.insert(terminal_id.clone());
                } else {
                    self.pane_shells.remove(&terminal_id);
                }
                let icon = field("icon")
                    .and_then(serde_json::Value::as_str)
                    .filter(|icon| phux_config_core::pane_icon::is_icon(icon))
                    .map(str::to_owned);
                if let Some(pane) = self
                    .topology
                    .as_mut()
                    .and_then(|topology| topology.pane_mut(&terminal_id))
                {
                    // Names the pane (`PaneDescriptor::label`); bindings
                    // re-read the topology on this event.
                    pane.foreground = foreground;
                    pane.icon = icon;
                    pane.password =
                        field("password").and_then(serde_json::Value::as_bool) == Some(true);
                }
                Event::BackgroundWork {
                    terminal_id,
                    running: field("background")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false),
                }
            }
        };
        self.push_event(event);
    }

    /// Preserve extension frames exactly once. Only our own read correlations
    /// are consumed; live metadata remains available to existing raw consumers.
    pub(super) fn roster_metadata_frame(&mut self, frame: FrameKind) -> Option<FrameKind> {
        match frame {
            FrameKind::MetadataValue { request_id, value }
                if self.roster.reads.contains_key(&request_id) =>
            {
                self.resolve_agent_metadata(request_id, value);
                None
            }
            frame @ FrameKind::MetadataChanged { .. } => {
                self.observe_agent_metadata(&frame);
                Some(frame)
            }
            frame => Some(frame),
        }
    }

    fn observe_agent_metadata(&mut self, frame: &FrameKind) {
        let FrameKind::MetadataChanged {
            scope: Scope::Resource(terminal_id),
            key,
            value,
            ..
        } = frame
        else {
            return;
        };
        let Some(key) = RosterKey::from_wire(key) else {
            return;
        };
        if !self.roster.subscribed.contains(terminal_id) || !self.roster.observes(terminal_id, key)
        {
            return;
        }
        for read in self
            .roster
            .reads
            .values_mut()
            .filter(|read| &read.terminal_id == terminal_id && read.key == key)
        {
            read.superseded = true;
            read.repeat = false;
        }
        self.publish_roster_value(terminal_id.clone(), key, value.clone(), true);
    }

    fn resolve_agent_metadata(&mut self, request_id: u32, value: Option<Vec<u8>>) {
        let Some(read) = self.roster.reads.remove(&request_id) else {
            return;
        };
        if !self.roster.subscribed.contains(&read.terminal_id)
            || !self.roster.observes(&read.terminal_id, read.key)
        {
            return;
        }
        if read.repeat {
            self.read_agent_metadata(read.terminal_id, read.key);
        } else if !read.superseded {
            self.publish_roster_value(read.terminal_id, read.key, value, false);
        }
    }

    pub(super) fn forget_agent_metadata(&mut self, terminal_id: &ResourceId) {
        self.roster.subscribed.remove(terminal_id);
        self.roster.denied.remove(terminal_id);
        self.roster.followed_ports.remove(terminal_id);
        // Retain correlations until their replies so they cannot leak as raw
        // extension replies or be mistaken for a new resource's declaration.
        for read in self
            .roster
            .reads
            .values_mut()
            .filter(|read| &read.terminal_id == terminal_id)
        {
            read.superseded = true;
            read.repeat = false;
        }
    }

    /// Settle a refused roster read; `None` when `request_id` is not one.
    /// `Some(true)` when the refusal is the grant's stable answer, which is
    /// no consumer's error: the runtime issued the read on its own.
    pub(super) fn agent_metadata_error(
        &mut self,
        request_id: u32,
        code: ErrorCode,
    ) -> Option<bool> {
        let read = self.roster.reads.remove(&request_id)?;
        if code == ErrorCode::PermissionDenied {
            // A grant never widens on a live connection,
            // so neither the read nor its subscription is ever retried here.
            self.roster.subscribed.remove(&read.terminal_id);
            self.roster.denied.insert(read.terminal_id);
            return Some(true);
        }
        // An error is not a retraction. It still settles the old read and
        // must preserve a refresh requested while that read was in flight.
        if read.repeat && self.roster.subscribed.contains(&read.terminal_id) {
            self.read_agent_metadata(read.terminal_id, read.key);
        } else if !read.superseded {
            // The declaration stays unknown while its subscription stays
            // live; the next inventory reads it again.
            self.roster.resync = true;
        }
        Some(false)
    }
}
