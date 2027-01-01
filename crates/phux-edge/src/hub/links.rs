//! Computers that open the link themselves, because nobody can reach them.
//!
//! One that is linked here as `inbound://` connects to this server, and stays.
//! A client's way to it is one more stream on that connection. For its part
//! this server connects to each computer in the config's `[[uplink]]`, and
//! whatever comes on a stream from there is let in as on its own socket.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::computers::Computers;
use super::way::{Reached, Ways};
use crate::uplink::{UplinkSource, Uplinks};
use phux_protocol::v2::host::Computer;

/// How long the other ends may take to hear that the links end.
const PARTS_WITHIN: Duration = Duration::from_secs(1);
/// How long the word to those that use the mail here may take to go out. Their
/// endpoint is the listener's, which is not idle while anybody else is there.
const SAID_WITHIN: Duration = Duration::from_millis(50);

/// See the [module](self).
#[derive(Debug)]
pub struct Links {
    ways: Rc<Ways>,
    uplinks: RefCell<Uplinks>,
    computers: Computers,
}

impl Links {
    /// Connect to the computers in `uplinks`, and bring what comes from there to
    /// the server on `socket`.
    #[must_use]
    pub fn start(ways: &Rc<Ways>, uplinks: Option<UplinkSource>, socket: &Path) -> Rc<Self> {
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
    ///
    /// # Errors
    ///
    /// The config can't be read.
    pub fn follow(&self) -> Result<(), String> {
        self.ways.inbound().set_leaving(false);
        let inbound = self.ways.follow();
        let computers = self.computers.follow(&self.ways);
        // One list that is wrong leaves the other alone.
        let uplinks = self.uplinks.borrow_mut().reload();
        inbound.and(computers).and(uplinks)
    }

    /// The computers that are linked here, and what runs on each.
    ///
    /// # Errors
    ///
    /// The config can't be read.
    pub async fn list(&self, reached: &Reached) -> Result<Vec<Computer>, String> {
        self.computers.list(reached, &self.ways).await
    }

    /// Wait until the computers that this server connects to have all that was
    /// said over these links by whoever left.
    pub async fn heard(&self) {
        let streams = self.uplinks.borrow().streams();
        streams.close();
        streams.wait().await;
    }

    /// End them all, so that whoever is at the other end opens the link again
    /// at once. Without a word it would first wait for the silence to be long.
    /// The word goes out while this waits, and may be lost on the way.
    pub async fn part(&self) {
        self.computers.part();
        let inbound = self.ways.inbound();
        let endpoints = inbound.endpoints();
        inbound.accept_only(&[]);
        let has_mail_links = inbound.has_mail_links();
        inbound.set_leaving(true);
        let supervisors = self.uplinks.borrow_mut().part();
        let heard = async {
            supervisors.wait().await;
            if has_mail_links {
                tokio::time::sleep(SAID_WITHIN).await;
            }
            for endpoint in endpoints {
                endpoint.wait_idle().await;
            }
        };
        drop(tokio::time::timeout(PARTS_WITHIN, heard).await);
    }
}
