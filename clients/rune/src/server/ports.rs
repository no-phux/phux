//! What the programs of the session on screen listen on, for a person who
//! looks for a page.

use std::collections::BTreeMap;

use phux_client::blocks::State;
use phux_client::ports::PortsRecord;
use phux_client_core::blocks::title;
use phux_client_runtime::local_forward::ports::{EPHEMERAL_FROM, reachable};
use phux_core::block::BlockKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::ToClient;
use phux_protocol::v2::terminal::{PORTS, PORTS_JSON};

use super::{Server, block_ref};

/// As each block said it last, and what is asked again.
#[derive(Debug, Default)]
pub(crate) struct Pages {
    /// The ports, and the block that listens on each.
    ports: BTreeMap<u16, BlockKey>,
    asked: BTreeMap<u32, BlockKey>,
}

impl Server {
    /// Ask every block of the session on screen. Any kind may say so.
    pub(crate) fn ask_pages(&mut self) {
        self.pages = Pages::default();
        let State::Here(welcome) = self.computer.state() else {
            return;
        };
        let blocks = self.look(|view, _| view.blocks().map(|block| block.key).collect());
        let blocks: Vec<BlockKey> = blocks.unwrap_or_default();
        for block in blocks {
            let to = wire::Target::Block(block_ref(welcome.host, block));
            let nothing = wire::Opaque::new(PORTS_JSON, "");
            let asked = self.computer.read(to, PORTS, nothing);
            self.pages.asked.extend(asked.map(|number| (number, block)));
        }
    }

    /// Take an answer. `false`: the message is about something else. One that
    /// has no ports to tell refuses, and nobody asked it by hand.
    pub(super) fn hear_pages(&mut self, message: &ToClient) -> bool {
        let number = match message {
            ToClient::BlockResult(answer) => Some(answer.request_id),
            ToClient::Failed(failed) => failed.request_id,
            _ => None,
        };
        let Some(block) = number.and_then(|number| self.pages.asked.remove(&number)) else {
            return false;
        };
        if let ToClient::BlockResult(answer) = message
            && let Ok(record) = serde_json::from_slice::<PortsRecord>(&answer.result.bytes)
        {
            let ports = reachable(&record.ports).into_iter();
            // Those above are for programs that talk to each other.
            let ports = ports.filter(|port| *port < EPHEMERAL_FROM);
            self.pages.ports.extend(ports.map(|port| (port, block)));
        }
        true
    }

    /// The ports that may have a page, each with what listens there.
    pub(crate) fn pages(&self) -> Vec<(u16, String)> {
        let pages = self.pages.ports.iter();
        let named = |(port, block): (&u16, &BlockKey)| {
            let name = self.look(|view, _| view.block(*block).map(|_| title(view, *block)));
            Some((*port, name??))
        };
        pages.filter_map(named).collect()
    }
}
