//! The other ports a forwarded page's pane serves (`docs/ssh.md#opening-links`).
//!
//! A page forwarded from another machine often calls a second port there (an
//! API beside the dev server) by its number, and that call hangs here until
//! the port is forwarded too. A client follows the pane's listening ports
//! (`ControlPlane::follow_ports`) and offers what it serves that no forward
//! reaches; it never forwards one unasked. A forward whose port the pane
//! stops serving is only marked: the dev server may come back.

use std::collections::BTreeSet;
use std::net::SocketAddr;

use super::open::refusal;
use super::{EnsureError, Forward, LocalForwards, Port, Remote};
use crate::control::ListeningPort;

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

/// The ports `listening` serves that none of `running` reaches, ascending:
/// the ones to offer.
#[must_use]
pub fn unforwarded(listening: &[ListeningPort], running: &[Forward]) -> Vec<u16> {
    let forwarded = |port: u16| {
        running
            .iter()
            .any(|forward| forward.remote == Remote::loopback(port))
    };
    reachable(listening)
        .into_iter()
        .filter(|port| !forwarded(*port))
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
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use super::*;
    use crate::control::PortFamily;

    fn on(address: IpAddr, port: u16) -> ListeningPort {
        let family = if address.is_ipv4() {
            PortFamily::Ipv4
        } else {
            PortFamily::Ipv6
        };
        ListeningPort {
            port,
            address,
            family,
            pid: 1,
        }
    }

    fn forward(local: u16, remote: u16) -> Forward {
        Forward {
            local: SocketAddr::from((Ipv4Addr::LOCALHOST, local)),
            remote: Remote::loopback(remote),
        }
    }

    #[test]
    fn only_ports_the_servers_localhost_dial_reaches_are_offered_once_each() {
        let listening = [
            on(Ipv4Addr::LOCALHOST.into(), 5173),
            on(Ipv6Addr::LOCALHOST.into(), 5173),
            on(Ipv4Addr::UNSPECIFIED.into(), 8080),
            on(Ipv6Addr::UNSPECIFIED.into(), 8080),
            on(Ipv4Addr::new(192, 168, 1, 4).into(), 9000),
            on(Ipv4Addr::LOCALHOST.into(), 3001),
        ];
        assert_eq!(
            reachable(&listening).into_iter().collect::<Vec<_>>(),
            [3001, 5173, 8080]
        );
        // The page's own port is forwarded, on another number here.
        assert_eq!(
            unforwarded(&listening, &[forward(50000, 5173)]),
            [3001, 8080]
        );
        assert_eq!(
            unforwarded(&listening, &[forward(50000, 5173), forward(3001, 3001)]),
            [8080]
        );
        assert!(unforwarded(&[], &[forward(50000, 5173)]).is_empty());
    }

    #[test]
    fn a_port_no_longer_listened_on_is_not_served() {
        let listening = [
            on(Ipv4Addr::LOCALHOST.into(), 5173),
            on(Ipv4Addr::new(10, 0, 0, 2).into(), 9000),
        ];
        assert!(served(&listening, 5173));
        assert!(!served(&listening, 8080));
        assert!(!served(&listening, 9000), "out of the forward's reach");
        assert!(!served(&[], 5173));
    }

    #[test]
    fn the_offer_names_every_port() {
        assert_eq!(
            offer("vite", "mini", &[8080]),
            "vite on mini also listens on localhost:8080. A page opened here can't reach it \
             until it is forwarded."
        );
        assert_eq!(
            offer("vite", "mini", &[3001, 8080, 9229]),
            "vite on mini also listens on localhost:3001, localhost:8080 and localhost:9229. \
             A page opened here can't reach them until they are forwarded."
        );
    }
}
