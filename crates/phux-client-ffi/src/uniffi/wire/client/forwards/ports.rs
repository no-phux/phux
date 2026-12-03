//! The other ports a forwarded page's pane serves
//! (`phux_client_runtime::local_forward::ports`): offered, never forwarded
//! unasked, and forwarded on exactly their number when accepted.

use std::net::SocketAddr;

use phux_client_runtime::local_forward::ports::{forward_called, offer};

use super::*;

/// The other ports a forwarded page's pane serves: a page that calls one by
/// number hangs until it is forwarded too.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct WirePortOffer {
    /// The ports, ascending; `forward_port` forwards each.
    pub ports: Vec<u16>,
    /// The offer, in words for a notice with a "Forward" button.
    pub message: String,
}

/// What `forward_port` did.
#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum WirePortForward {
    /// The port listens on this device at the same number.
    Forwarded { local_port: u16 },
    /// Why it was not forwarded, in words for a notice.
    Refused { message: String },
}

#[uniffi::export]
impl RemoteClient {
    /// What to offer forwarding beside a page forwarded from
    /// `terminal_id`'s pane: the ports it serves that the page can't reach
    /// and no earlier offer named, with the offer in words. Each port is
    /// offered once, as Rune's tips are, and never forwarded unasked; ports
    /// a bind to port 0 gets (32768 and up) are left out. `None` when there
    /// is nothing new, or the pane's ports are not known: they are followed
    /// while a forward from it runs, never a satellite pane's.
    /// `WireEvent::PortsChanged` says when to ask again.
    pub fn port_offer(&self, terminal_id: String) -> Option<WirePortOffer> {
        let terminal = id::parse(&terminal_id)?;
        let client = self.runtime_client()?;
        let listening = client.listening_ports(&terminal)?;
        let running = self.forwarding.list();
        let ports = (self.forwarding.offers.lock().unwrap()).fresh(&terminal, &listening, &running);
        if ports.is_empty() {
            return None;
        }
        let pane = (client.topology())
            .and_then(|topology| {
                topology
                    .pane(&terminal)
                    .map(phux_client_runtime::control::PaneDescriptor::label)
            })
            .unwrap_or(terminal_id);
        let message = offer(&pane, &self.machine_name(), &ports);
        Some(WirePortOffer { ports, message })
    }

    /// Every port `terminal_id`'s pane serves now that a page forwarded from
    /// it can't reach yet, ascending, offered before or not: what a list of
    /// "Forward" rows shows (Rune's palette), where [`Self::port_offer`] is
    /// the one-time tip. A port the pane stops serving leaves it and one that
    /// comes back returns. Empty when no forward from the pane runs or its
    /// ports are not known. `WireEvent::PortsChanged` says when to ask again.
    pub fn offerable_ports(&self, terminal_id: String) -> Vec<u16> {
        let Some(terminal) = id::parse(&terminal_id) else {
            return Vec::new();
        };
        let Some(listening) = self
            .runtime_client()
            .and_then(|client| client.listening_ports(&terminal))
        else {
            return Vec::new();
        };
        let running = self.forwarding.list();
        (self.forwarding.offers.lock().unwrap()).offerable(&terminal, &listening, &running)
    }

    /// Forward `port` from `terminal_id`'s machine for a page that calls it
    /// by number: on exactly that number here, or the page still misses it.
    pub fn forward_port(&self, terminal_id: String, port: u16) -> WirePortForward {
        let forwarded = self.forward_called(&terminal_id, port);
        match forwarded {
            Ok(local) => WirePortForward::Forwarded {
                local_port: local.port(),
            },
            Err(message) => WirePortForward::Refused { message },
        }
    }
}

impl RemoteClient {
    fn forward_called(&self, terminal_id: &str, port: u16) -> Result<SocketAddr, String> {
        if port == 0 {
            return Err(
                "Port 0 isn't a port a page can call, so nothing was forwarded.".to_owned(),
            );
        }
        let terminal = id::parse(terminal_id)
            .ok_or_else(|| "That pane isn't known here, so nothing was forwarded.".to_owned())?;
        self.with_forwards(&terminal, port, |forwards, machine| {
            forward_called(forwards, port, machine)
        })
    }

    /// Forwards stopped: stop following the panes none comes from now.
    pub(super) fn retire_ports(&self) {
        let running = self.forwarding.list();
        let gone = self.forwarding.offers.lock().unwrap().retire(&running);
        if let Some(client) = self.runtime_client() {
            for terminal in &gone {
                client.with_control(|control| control.unfollow_ports(terminal));
            }
        }
    }
}
