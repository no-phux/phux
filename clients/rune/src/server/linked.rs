//! The computers that this one has linked, with their sessions, for the list
//! that a person opens.

use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{AWAY, AwayAsked, COMPUTERS, Computer, JSON};
use phux_protocol::v2::server::ToClient;

use super::Server;

/// The list as it was read last, and the request for a newer one.
#[derive(Debug, Default)]
pub(crate) struct Linked {
    list: Vec<Computer>,
    asked: Option<u32>,
}

impl Linked {
    pub(crate) fn list(&self) -> &[Computer] {
        &self.list
    }
}

impl Server {
    /// Ask it to say what waits at `to` once this connection is gone. False:
    /// it does not answer.
    pub(crate) fn goes_away(&mut self, device: &str, to: serde_json::Value) -> bool {
        let ask = AwayAsked {
            device: device.to_owned(),
            to: Some(to),
        };
        let Ok(args) = serde_json::to_vec(&ask) else {
            return false;
        };
        let args = wire::Opaque::new(JSON, args);
        self.away = self.computer.call(wire::Target::Host, AWAY, args);
        self.away.is_some()
    }

    /// Have the list. Asking for it opens a connection to each of them there,
    /// so it is asked for when somebody looks.
    pub(crate) fn ask_linked(&mut self) {
        let ask = wire::Opaque::new(JSON, "{}");
        self.linked.asked = self.computer.read(wire::Target::Host, COMPUTERS, ask);
    }

    /// Take the list. `false`: the message is about something else.
    pub(super) fn hear_linked(&mut self, message: &ToClient) -> bool {
        let (number, list) = match message {
            ToClient::BlockResult(answer) => (
                Some(answer.request_id),
                serde_json::from_slice(&answer.result.bytes).unwrap_or_default(),
            ),
            // A device that may not see them has none.
            ToClient::Failed(failed) => (failed.request_id, Vec::new()),
            _ => return false,
        };
        if number.is_none() || number != self.linked.asked {
            return false;
        }
        self.linked = Linked { list, asked: None };
        true
    }
}
