//! Projecting a decoded Terminal-scoped roster metadata value onto the live
//! topology and the consumer event queue.

use phux_protocol::wire::frame::{PaneNotify, PaneUnseen, decode_pane_parent};

use super::super::{ControlPlane, Event, ResourceId};
use super::RosterKey;

impl ControlPlane {
    /// Publish one key's current value as its event.
    pub(super) fn publish_roster_value(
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
            RosterKey::Recap => {
                let Some(pane) =
                    (self.topology.as_mut()).and_then(|topology| topology.pane_mut(&terminal_id))
                else {
                    return;
                };
                pane.recap = value
                    .as_deref()
                    .and_then(phux_client_core::recap::Recap::parse);
                Event::TopologyChanged
            }
            RosterKey::SizedBy => {
                let Some(pane) =
                    (self.topology.as_mut()).and_then(|topology| topology.pane_mut(&terminal_id))
                else {
                    return;
                };
                pane.sized_by = value
                    .as_deref()
                    .and_then(phux_client_core::sized_by::SizedBy::parse);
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
            RosterKey::Asked => self.asked_state(terminal_id, value.is_some(), live),
            RosterKey::Occupant => self.publish_occupant(terminal_id, value),
        };
        self.push_event(event);
    }

    fn publish_occupant(&mut self, terminal_id: ResourceId, value: Option<Vec<u8>>) -> Event {
        let record =
            value.and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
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
            pane.password = field("password").and_then(serde_json::Value::as_bool) == Some(true);
        }
        Event::BackgroundWork {
            terminal_id,
            running: field("background")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        }
    }
}
