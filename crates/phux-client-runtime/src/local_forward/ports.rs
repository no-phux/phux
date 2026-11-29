//! The other ports a forwarded page's pane serves (`docs/ssh.md#opening-links`).
//!
//! A page forwarded from another machine often calls a second port there (an
//! API beside the dev server) by its number, and that call hangs here until
//! the port is forwarded too. A client follows the pane's listening ports
//! (`ControlPlane::follow_ports`) while a forward from it runs, and offers
//! what it serves that no forward reaches, each port once; it never forwards
//! one unasked. A forward whose port the pane stops serving is only marked:
//! the dev server may come back. [`PortOffers`] is that memory, the one Rune
//! and the phone apps keep.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;

use phux_protocol::ids::ResourceId;

use super::open::refusal;
use super::{EnsureError, Forward, LocalForwards, Port, Remote};
use crate::control::ListeningPort;

/// The lowest port never offered.
///
/// It is where operating systems start the range a bind to port 0 is given
/// a port from (Linux from 32768, macOS and Windows from 49152). Test runners, debuggers' and editors' helpers, and MCP
/// servers listen there for seconds at a time; a dev server or API a page
/// calls picks a fixed number below it. The remote's own range is not known
/// here, so this is the lowest of them. A port the user opened a link to is
/// forwarded whatever its number.
pub const EPHEMERAL_FROM: u16 = 32768;

/// The ports in `listening` a forward reaches, each once, ascending: bound to
/// loopback or to every interface. One bound to another address is out of
/// reach of the server's `localhost` dial.
#[must_use]
pub fn reachable(listening: &[ListeningPort]) -> BTreeSet<u16> {
    listening
        .iter()
        .filter(|entry| entry.is_loopback() || entry.is_any_interface())
        .map(|entry| entry.port)
        .collect()
}

/// Whether a pane listening on `listening` still serves `port` where a
/// forward reaches it.
///
/// Ask only with ports that are known: one not followed yet, unanswered, or
/// a satellite pane's is no reason to mark a forward.
#[must_use]
pub fn served(listening: &[ListeningPort], port: u16) -> bool {
    reachable(listening).contains(&port)
}

/// What a client remembers of the panes its forwards came from.
#[derive(Debug, Default)]
pub struct PortOffers {
    /// The pane each forwarded remote port came from: a link opened from
    /// it, or one of its ports accepted.
    origins: BTreeMap<u16, ResourceId>,
    /// Ports already offered, so each is offered once.
    told: BTreeSet<(ResourceId, u16)>,
}

impl PortOffers {
    /// A forward of `port` from `terminal`'s pane started: follow the pane's
    /// ports (`ControlPlane::follow_ports`) from now on.
    pub fn forwarded(&mut self, terminal: &ResourceId, port: u16) {
        self.origins.insert(port, terminal.clone());
    }

    /// The pane the forward to `remote_port` came from.
    #[must_use]
    pub fn origin(&self, remote_port: u16) -> Option<&ResourceId> {
        self.origins.get(&remote_port)
    }

    /// The panes a running forward came from.
    #[must_use]
    pub fn panes(&self, running: &[Forward]) -> BTreeSet<ResourceId> {
        running
            .iter()
            .filter_map(|forward| self.origins.get(&forward.remote.port).cloned())
            .collect()
    }

    /// The ports `terminal`, listening on `listening`, serves that a page
    /// from it can't reach yet, ascending: none unless a forward from it
    /// runs. A port a link was opened to is reached at any local number;
    /// any other only at its own, since the page calls it by number.
    #[must_use]
    pub fn offerable(
        &self,
        terminal: &ResourceId,
        listening: &[ListeningPort],
        running: &[Forward],
    ) -> Vec<u16> {
        if !self.panes(running).contains(terminal) {
            return Vec::new();
        }
        let reached = |port: u16| {
            let opened = self.origins.contains_key(&port);
            running.iter().any(|forward| {
                forward.remote == Remote::loopback(port) && (opened || forward.local.port() == port)
            })
        };
        reachable(listening)
            .into_iter()
            .filter(|port| *port < EPHEMERAL_FROM && !reached(*port))
            .collect()
    }

    /// The [`Self::offerable`] ports not offered before, now remembered as
    /// offered: what a new offer names.
    pub fn fresh(
        &mut self,
        terminal: &ResourceId,
        listening: &[ListeningPort],
        running: &[Forward],
    ) -> Vec<u16> {
        let offerable = self.offerable(terminal, listening, running);
        offerable
            .into_iter()
            .filter(|port| self.told.insert((terminal.clone(), *port)))
            .collect()
    }

    /// Forget the forwards no longer `running`, and say which panes no
    /// forward comes from any more: stop following their ports
    /// (`ControlPlane::unfollow_ports`). Their ports are offered afresh if a
    /// link from them is forwarded again.
    pub fn retire(&mut self, running: &[Forward]) -> Vec<ResourceId> {
        let before: BTreeSet<ResourceId> = self.origins.values().cloned().collect();
        let live = |port: &u16| running.iter().any(|f| f.remote == Remote::loopback(*port));
        self.origins.retain(|port, _| live(port));
        let after: BTreeSet<ResourceId> = self.origins.values().cloned().collect();
        let gone: Vec<ResourceId> = before.difference(&after).cloned().collect();
        self.told.retain(|(terminal, _)| !gone.contains(terminal));
        gone
    }
}

/// Forward `port` from the server on `machine` for a page that calls it by
/// number: on exactly that number here, or the page still misses it.
///
/// # Errors
/// Why it was not forwarded, in words for a notice.
pub fn forward_called(
    forwards: &LocalForwards,
    port: u16,
    machine: &str,
) -> Result<SocketAddr, String> {
    if port == 0 {
        return Err("Port 0 isn't a port a page can call, so nothing was forwarded.".to_owned());
    }
    forwards
        .ensure(port, Port::Same)
        .map_err(|error| match error {
            EnsureError::PortTaken(port) => format!(
                "Port {port} is in use on this machine, so a page here can't reach \
                 localhost:{port} on {machine} through it. Free it and try again."
            ),
            error => refusal(machine, port, &error),
        })
}

/// The offer to forward `ports`, which `pane` on `machine` serves beside a
/// page forwarded from it, in words.
#[must_use]
pub fn offer(pane: &str, machine: &str, ports: &[u16]) -> String {
    let named: Vec<String> = ports
        .iter()
        .map(|port| format!("localhost:{port}"))
        .collect();
    let (listed, them) = match named.as_slice() {
        [one] => (one.clone(), "it until it is"),
        [rest @ .., last] => (
            format!("{} and {last}", rest.join(", ")),
            "them until they are",
        ),
        [] => (String::new(), "it until it is"),
    };
    format!(
        "{pane} on {machine} also listens on {listed}. A page opened here can't reach {them} forwarded."
    )
}

#[cfg(test)]
mod tests;
