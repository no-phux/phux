//! `phux forward @N`: forward the ports pane @N listens on (the server's
//! `phux.ports/v1` record, `docs/building.md#which-ports-a-pane-listens-on`),
//! or `@N:PORT` for one of them.

use phux_client::attach::connection::Connection;
use phux_client::ports::{ListeningPort, read_ports_on};
use phux_protocol::ids::ResourceId;

/// A pane and, optionally, the one port of it to forward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::commands) struct PaneForward {
    pane: u32,
    port: Option<u16>,
}

impl PaneForward {
    /// `@N` or `@N:PORT`.
    pub(super) fn parse(raw: &str) -> Result<Self, String> {
        const USAGE: &str = "expected @N or @N:PORT";
        let rest = raw.strip_prefix('@').ok_or(USAGE)?;
        let (pane, port) = match rest.split_once(':') {
            Some((pane, port)) => (pane, Some(port)),
            None => (rest, None),
        };
        let pane = pane.parse::<u32>().map_err(|_| USAGE.to_owned())?;
        let port = port
            .map(|port| {
                port.parse::<u16>()
                    .ok()
                    .filter(|&port| port != 0)
                    .ok_or(USAGE)
            })
            .transpose()?;
        Ok(Self { pane, port })
    }

    pub(in crate::commands) fn label(&self) -> String {
        crate::commands::attach::far::address(&ResourceId::local(self.pane))
    }

    /// The ports to forward, read from the server on `conn`.
    pub(super) async fn ports(&self, conn: &mut Connection) -> Result<Vec<u16>, String> {
        let terminal = ResourceId::local(self.pane);
        let mut notices = Vec::new();
        let listening = read_ports_on(conn, &terminal, 1, &mut notices)
            .await
            .map_err(|err| format!("cannot read {}'s ports: {err}", self.label()))?;
        let Some(listening) = listening else {
            let why = notices
                .first()
                .map_or("the server has no ports for it yet", String::as_str);
            return Err(format!(
                "cannot tell which ports {} listens on: {why}",
                self.label()
            ));
        };
        self.pick(&listening)
    }

    /// What to forward from what the pane listens on: the one port asked
    /// for, else every one the server's loopback reaches.
    pub(in crate::commands) fn pick(
        &self,
        listening: &[ListeningPort],
    ) -> Result<Vec<u16>, String> {
        let reachable: Vec<u16> = {
            let mut ports: Vec<u16> = listening
                .iter()
                .filter(|port| reachable_from_loopback(port))
                .map(|port| port.port)
                .collect();
            ports.sort_unstable();
            ports.dedup();
            ports
        };
        match self.port {
            Some(port) if reachable.contains(&port) => Ok(vec![port]),
            Some(port) => Err(format!(
                "{} does not listen on port {port} where the server can reach it",
                self.label()
            )),
            None if reachable.is_empty() => Err(format!(
                "{} listens on no port the server can reach (loopback or every address)",
                self.label()
            )),
            None => Ok(reachable),
        }
    }
}

/// A socket the server's loopback dial reaches: bound to loopback, or to
/// every address.
fn reachable_from_loopback(port: &ListeningPort) -> bool {
    port.is_loopback() || port.address.is_unspecified()
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use phux_client::ports::{ListeningPort, PortFamily};

    use super::PaneForward;

    fn listening(address: &str, port: u16) -> ListeningPort {
        let address: IpAddr = address.parse().unwrap();
        ListeningPort {
            port,
            address,
            family: if address.is_ipv4() {
                PortFamily::Ipv4
            } else {
                PortFamily::Ipv6
            },
            pid: 1,
        }
    }

    #[test]
    fn a_pane_target_is_at_n_or_at_n_and_a_port() {
        assert_eq!(
            PaneForward::parse("@3"),
            Ok(PaneForward {
                pane: 3,
                port: None
            })
        );
        assert_eq!(
            PaneForward::parse("@3:5173"),
            Ok(PaneForward {
                pane: 3,
                port: Some(5173)
            })
        );
        for bad in ["3", "@", "@x", "@3:", "@3:0", "@3:x", "@3:65536"] {
            assert!(PaneForward::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_port_the_servers_loopback_reaches_is_forwarded_once() {
        let ports = [
            listening("127.0.0.1", 5173),
            listening("::1", 5173),
            listening("::", 3000),
            listening("0.0.0.0", 8080),
            listening("192.168.1.4", 9000),
        ];
        let all = PaneForward::parse("@3").unwrap();
        assert_eq!(all.pick(&ports), Ok(vec![3000, 5173, 8080]));
        let one = PaneForward::parse("@3:8080").unwrap();
        assert_eq!(one.pick(&ports), Ok(vec![8080]));
        // A port bound to another interface is out of the server's reach.
        assert!(PaneForward::parse("@3:9000").unwrap().pick(&ports).is_err());
        assert!(all.pick(&[listening("192.168.1.4", 9000)]).is_err());
    }
}
