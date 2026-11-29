//! The other ports a forwarded page's pane serves
//! (`phux_client_runtime::local_forward::ports`): a page often calls a second
//! port by its number, which hangs here until that port is forwarded too.
//! Forwarding a link follows its pane's listening ports; each port it serves
//! that no forward reaches is offered once in a tip and stays in the
//! palette. Nothing is forwarded unasked, and a forward whose port the pane
//! stops serving is marked, not stopped: the dev server may come back.

use std::collections::{BTreeMap, BTreeSet};

use phux_client_runtime::control::ListeningPort;
use phux_client_runtime::local_forward::open::out_of_reach;
use phux_client_runtime::local_forward::ports::{forward_called, offer, served, unforwarded};
use phux_protocol::ids::ResourceId;

use super::super::{Desk, NoticeKind};
use crate::palette::{Item, Target};

/// What this connection knows of the panes its forwards came from.
#[derive(Debug, Default)]
pub(in crate::desk) struct Ports {
    /// The pane each forwarded remote port was opened from.
    origins: BTreeMap<u16, ResourceId>,
    /// Ports already offered in a tip: a change offers only new ones.
    told: BTreeSet<(ResourceId, u16)>,
    /// What the tip's button forwards.
    offered: Vec<(ResourceId, u16)>,
}

impl Desk {
    /// `terminal`'s link was forwarded from its `port`: follow the pane's
    /// ports, and offer the others it serves already.
    pub(in crate::desk) fn forwarded_from(&mut self, terminal: &ResourceId, port: u16) {
        let ports = &mut self.connection.forwards.ports;
        ports.origins.insert(port, terminal.clone());
        if let Some(client) = &self.connection.client {
            client.follow_ports(terminal);
        }
        self.offer_ports(terminal);
    }

    /// A followed pane's listening ports changed. True when a tip went up.
    pub(in crate::desk) fn ports_changed(&mut self, terminal: &ResourceId) -> bool {
        self.offer_ports(terminal)
    }

    /// Offer the ports `terminal` serves that no forward reaches and no tip
    /// offered yet. True when a tip went up.
    fn offer_ports(&mut self, terminal: &ResourceId) -> bool {
        if !self.forwarding_panes().contains(terminal) {
            return false;
        }
        let unforwarded = self.unforwarded_from(terminal);
        let told = &mut self.connection.forwards.ports.told;
        let fresh: Vec<u16> = (unforwarded.into_iter())
            .filter(|port| told.insert((terminal.clone(), *port)))
            .collect();
        if fresh.is_empty() {
            return false;
        }
        let text = offer(&self.pane_name(terminal), self.machines.label(), &fresh);
        self.connection.forwards.ports.offered =
            fresh.iter().map(|port| (terminal.clone(), *port)).collect();
        self.offer(text, "Forward", Self::forward_offered);
        true
    }

    /// The tip's button: forward every port it offered.
    fn forward_offered(&mut self) {
        let offered = std::mem::take(&mut self.connection.forwards.ports.offered);
        for (terminal, port) in offered {
            self.forward_port(&terminal, port);
        }
    }

    /// Forward `port` from `terminal`'s machine for a page that calls it by
    /// number, on exactly that number here.
    pub(in crate::desk) fn forward_port(&mut self, terminal: &ResourceId, port: u16) {
        let machine = self.machines.label().to_owned();
        if let Some(why) = out_of_reach(terminal, &machine) {
            self.say(NoticeKind::Error, why);
            return;
        }
        let forwarded = self
            .local_forwards()
            .and_then(|forwards| forward_called(forwards, port, &machine));
        match forwarded {
            Ok(_) => {
                let ports = &mut self.connection.forwards.ports;
                ports.origins.insert(port, terminal.clone());
                self.say(
                    NoticeKind::Info,
                    format!("Forwarding localhost:{port} from {machine}"),
                );
            }
            Err(why) => self.say(NoticeKind::Error, why),
        }
    }

    /// The palette's rows offering each port a forwarded page's pane serves
    /// that no forward reaches.
    pub(in crate::desk) fn port_offer_items(&self) -> Vec<Item> {
        let machine = self.machines.label();
        let mut items = Vec::new();
        for terminal in self.forwarding_panes() {
            let pane = self.pane_name(&terminal);
            let ports = self.unforwarded_from(&terminal);
            items.extend(ports.into_iter().map(|port| Item {
                title: format!("Forward localhost:{port} from {pane}"),
                detail: machine.to_owned(),
                kind: "forward",
                target: Target::ForwardPort(terminal.clone(), port),
            }));
        }
        items
    }

    /// What a forward to `remote_port` adds to its palette row: a mark once
    /// the pane it came from stops serving that port. Marked, not stopped:
    /// the dev server may come back.
    pub(in crate::desk) fn served_mark(&self, remote_port: u16) -> &'static str {
        if self.forward_served(remote_port) == Some(false) {
            " (nothing listening there now)"
        } else {
            ""
        }
    }

    /// Whether the pane the forward to `remote_port` came from still serves
    /// it; `None` when that is not known.
    fn forward_served(&self, remote_port: u16) -> Option<bool> {
        let terminal = self.connection.forwards.ports.origins.get(&remote_port)?;
        listening(self, terminal).map(|listening| served(&listening, remote_port))
    }

    /// The ports `terminal` serves that no running forward reaches; none
    /// when its ports are not known.
    fn unforwarded_from(&self, terminal: &ResourceId) -> Vec<u16> {
        let running = self.connection.forwards.running.as_ref();
        running
            .zip(listening(self, terminal))
            .map(|(running, listening)| unforwarded(&listening, &running.list()))
            .unwrap_or_default()
    }

    /// The panes a running forward came from.
    fn forwarding_panes(&self) -> BTreeSet<ResourceId> {
        let Some(running) = &self.connection.forwards.running else {
            return BTreeSet::new();
        };
        let origins = &self.connection.forwards.ports.origins;
        running
            .list()
            .iter()
            .filter_map(|forward| origins.get(&forward.remote.port).cloned())
            .collect()
    }

    fn pane_name(&self, terminal: &ResourceId) -> String {
        self.pane_called(terminal)
            .unwrap_or_else(|| terminal.to_string())
    }
}

/// `terminal`'s listening ports, when followed and known.
fn listening(desk: &Desk, terminal: &ResourceId) -> Option<Vec<ListeningPort>> {
    desk.connection.client.as_ref()?.listening_ports(terminal)
}

#[cfg(test)]
mod tests;
