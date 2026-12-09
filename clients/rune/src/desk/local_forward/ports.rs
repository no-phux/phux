//! The other ports a forwarded page's pane serves
//! (`phux_client_runtime::local_forward::ports`): a page often calls a second
//! port by its number, which hangs here until that port is forwarded too.
//! Forwarding a link follows its pane's listening ports until no forward
//! from it runs; each port it serves that the page can't reach is offered
//! once in a tip and stays in the palette. Nothing is forwarded unasked, and
//! a forward whose port the pane stops serving is marked, not stopped: the
//! dev server may come back.

use std::collections::BTreeMap;

use phux_client_runtime::control::ListeningPort;
use phux_client_runtime::local_forward::Forward;
use phux_client_runtime::local_forward::open::out_of_reach;
use phux_client_runtime::local_forward::ports::{PortOffers, forward_called, offer, served};
use phux_protocol::ids::ResourceId;

use super::super::{Desk, NoticeKind};
use crate::palette::{Item, Target};

/// What this connection knows of the panes its forwards came from.
#[derive(Debug, Default)]
pub(in crate::desk) struct Ports {
    offers: PortOffers,
    /// What each tip's button forwards, by its toast.
    tips: BTreeMap<u64, Vec<(ResourceId, u16)>>,
}

impl Desk {
    /// `terminal`'s link was forwarded from its `port`: follow the pane's
    /// ports, and offer the others it serves already.
    pub(in crate::desk) fn forwarded_from(&mut self, terminal: &ResourceId, port: u16) {
        self.connection
            .forwards
            .ports
            .offers
            .forwarded(terminal, port);
        if let Some(client) = &self.connection.client {
            client.with_control(|control| control.follow_ports(terminal));
        }
        self.offer_ports(terminal);
    }

    /// A followed pane's listening ports changed. True when the window did:
    /// a tip went up, or its forwards' palette rows may read otherwise.
    pub(in crate::desk) fn ports_changed(&mut self, terminal: &ResourceId) -> bool {
        let shown = (self.connection.forwards.ports.offers)
            .panes(&self.running_forwards())
            .contains(terminal);
        self.offer_ports(terminal) || shown
    }

    /// Offer the ports `terminal` serves that its page can't reach and no
    /// tip offered yet. True when a tip went up.
    fn offer_ports(&mut self, terminal: &ResourceId) -> bool {
        let Some(listening) = listening(self, terminal) else {
            return false;
        };
        let running = self.running_forwards();
        let ports = &mut self.connection.forwards.ports;
        let fresh = ports.offers.fresh(terminal, &listening, &running);
        if fresh.is_empty() {
            return false;
        }
        let text = offer(&self.pane_name(terminal), self.machines.label(), &fresh);
        self.offer(text.clone(), "Forward", Self::forward_offered);
        let named = fresh.iter().map(|port| (terminal.clone(), *port)).collect();
        if let Some(id) = self.toast_saying(&text) {
            self.connection.forwards.ports.tips.insert(id, named);
        }
        self.forget_gone_tips();
        true
    }

    /// A tip's button: forward the ports that tip named.
    fn forward_offered(&mut self) {
        let named = self
            .offer_taken()
            .and_then(|id| self.connection.forwards.ports.tips.remove(&id))
            .unwrap_or_default();
        for (terminal, port) in named {
            self.forward_port(&terminal, port);
        }
    }

    /// Drop what tips no longer up would have forwarded.
    fn forget_gone_tips(&mut self) {
        let up: Vec<u64> = self.toasts().entries().iter().map(|e| e.id).collect();
        (self.connection.forwards.ports.tips).retain(|id, _| up.contains(id));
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
                self.connection
                    .forwards
                    .ports
                    .offers
                    .forwarded(terminal, port);
                self.say(
                    NoticeKind::Info,
                    format!("Forwarding localhost:{port} from {machine}"),
                );
            }
            Err(why) => self.say(NoticeKind::Error, why),
        }
    }

    /// Forwards stopped: stop following the panes none comes from now.
    pub(in crate::desk) fn retire_ports(&mut self) {
        let running = self.running_forwards();
        let gone = self.connection.forwards.ports.offers.retire(&running);
        if let Some(client) = &self.connection.client {
            for terminal in &gone {
                client.with_control(|control| control.unfollow_ports(terminal));
            }
        }
    }

    /// The palette's rows offering each port a forwarded page's pane serves
    /// that the page can't reach.
    pub(in crate::desk) fn port_offer_items(&self) -> Vec<Item> {
        let running = self.running_forwards();
        let offers = &self.connection.forwards.ports.offers;
        let machine = self.machines.label();
        let mut items = Vec::new();
        for terminal in offers.panes(&running) {
            let Some(listening) = listening(self, &terminal) else {
                continue;
            };
            let pane = self.pane_name(&terminal);
            let ports = offers.offerable(&terminal, &listening, &running);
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
        let terminal = self.connection.forwards.ports.offers.origin(remote_port)?;
        listening(self, terminal).map(|listening| served(&listening, remote_port))
    }

    fn running_forwards(&self) -> Vec<Forward> {
        (self.connection.forwards.running.as_ref()).map_or_else(
            Vec::new,
            phux_client_runtime::local_forward::LocalForwards::list,
        )
    }

    fn pane_name(&self, terminal: &ResourceId) -> String {
        self.pane_called(terminal)
            .unwrap_or_else(|| self.unnamed_pane(terminal))
    }
}

/// `terminal`'s listening ports, when followed and known.
fn listening(desk: &Desk, terminal: &ResourceId) -> Option<Vec<ListeningPort>> {
    desk.connection.client.as_ref()?.listening_ports(terminal)
}

#[cfg(test)]
mod tests;
