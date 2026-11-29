//! The other ports a forwarded page's pane serves
//! (`phux_client_runtime::local_forward::ports`): offered, never forwarded
//! unasked, and forwarded on exactly their number when accepted.

use phux_client_runtime::local_forward::ports::{forward_called, offer, unforwarded};

use super::*;

/// The other ports a forwarded page's pane serves: a page that calls one by
/// number hangs until it is forwarded too.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct WirePortOffer {
    /// The ports, ascending; `forward_port` forwards one.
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
    /// The ports `terminal_id`'s pane serves that no forward reaches, to
    /// offer beside a page forwarded from it; never forwarded unasked.
    /// `None` when there are none, or its ports are not known: a pane's
    /// ports are followed once a link from it is forwarded, never a
    /// satellite pane's, and `WireEvent::PortsChanged` says when to ask
    /// again.
    pub fn suggested_forwards(&self, terminal_id: String) -> Option<WirePortOffer> {
        let terminal = id::parse(&terminal_id)?;
        let client = self.runtime_client()?;
        let listening = client.listening_ports(&terminal)?;
        let ports = {
            let running = self.forwarding.running.lock().unwrap();
            unforwarded(&listening, &running.as_ref()?.forwards.list())
        };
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

    /// Forward `port` from `terminal_id`'s machine for a page that calls it
    /// by number: on exactly that number here, or the page still misses it.
    pub fn forward_port(&self, terminal_id: String, port: u16) -> WirePortForward {
        let forwarded = id::parse(&terminal_id)
            .ok_or_else(|| "That pane isn't known here, so nothing was forwarded.".to_owned())
            .and_then(|terminal| {
                self.with_forwards(&terminal, port, |forwards, machine| {
                    forward_called(forwards, port, machine)
                })
            });
        match forwarded {
            Ok(local) => WirePortForward::Forwarded {
                local_port: local.port(),
            },
            Err(message) => WirePortForward::Refused { message },
        }
    }
}
