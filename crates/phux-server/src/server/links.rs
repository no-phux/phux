//! Computers that open the link themselves, because nobody can reach them.
//!
//! One that is linked here as `inbound://` connects to this server, and stays.
//! A client's way to it is one more stream on that connection. For its part
//! this server connects to each computer in the config's `[[uplink]]`, and
//! whatever comes on a stream from there is let in as on its own socket.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use tokio_util::sync::CancellationToken;

use super::computers::Computers;
use super::host::Host;
use super::way::Ways;
use crate::uplink::{UplinkSource, Uplinks};
use phux_protocol::v2::host::Computer;

/// See the [module](self).
#[derive(Debug)]
pub(super) struct Links {
    ways: Rc<Ways>,
    uplinks: RefCell<Uplinks>,
    computers: Computers,
}

impl Links {
    pub(super) fn start(ways: &Rc<Ways>, uplinks: Option<UplinkSource>, socket: &Path) -> Rc<Self> {
        let mut dials = Uplinks::default();
        // Only `part` ends them: when the server does, clients have to hear of
        // it over these links.
        dials.arm(uplinks, socket.to_owned(), CancellationToken::new());
        let links = Self {
            ways: ways.clone(),
            uplinks: RefCell::new(dials),
            computers: Computers::default(),
        };
        if let Err(why) = links.follow() {
            tracing::error!(%why, "computers that connect by themselves are not linked");
        }
        Rc::new(links)
    }

    /// Do what the config says now. A link that it still has goes on.
    pub(super) fn follow(&self) -> Result<(), String> {
        self.ways.inbound().set_leaving(false);
        let inbound = self.ways.follow();
        let computers = self.computers.follow(&self.ways);
        // One list that is wrong leaves the other alone.
        let uplinks = self.uplinks.borrow_mut().reload();
        inbound.and(computers).and(uplinks)
    }

    /// The computers that are linked here, and what runs on each.
    pub(super) async fn list(&self, host: &Host) -> Result<Vec<Computer>, String> {
        self.computers.list(host, &self.ways).await
    }

    /// Wait until the computers that this server connects to have all that was
    /// said over these links by whoever left.
    pub(super) async fn heard(&self) {
        let streams = self.uplinks.borrow().streams();
        streams.close();
        streams.wait().await;
    }

    /// End them all, so that whoever is at the other end opens the link again
    /// at once. Without a word it would first wait for the silence to be long.
    pub(super) fn part(&self) {
        self.computers.part();
        self.ways.inbound().set_leaving(true);
        self.ways.inbound().accept_only(&[]);
        self.uplinks.borrow_mut().apply(Vec::new());
    }
}
