//! The TCP ports a Terminal's process tree listens on: the server-owned
//! `phux.ports/v1` record (`docs/building.md#which-ports-a-pane-listens-on`),
//! read once or followed by `phux watch` as `ports_changed`.

pub use phux_core::process::{ListeningPort, PortFamily, PortsRecord};
pub use phux_protocol::wire::frame::RESOURCE_PORTS_KEY;

/// The listening sockets in a `phux.ports/v1` value; `None` when it does
/// not parse.
#[must_use]
pub(crate) fn parse_ports(bytes: &[u8]) -> Option<Vec<ListeningPort>> {
    serde_json::from_slice::<PortsRecord>(bytes)
        .ok()
        .map(|record| record.ports)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{ScriptSpec, serve_one};

    struct PortsRead {
        ports: Option<Vec<ListeningPort>>,
        unreachable: Vec<String>,
    }

    #[test]
    fn a_record_parses_and_garbage_is_no_answer() {
        let ports =
            parse_ports(br#"{"ports":[{"port":5173,"address":"::1","family":"ipv6","pid":9}]}"#)
                .expect("parses");
        assert_eq!(ports[0].port, 5173);
        assert!(ports[0].is_loopback());
        assert_eq!(parse_ports(br#"{"ports":[]}"#), Some(Vec::new()));
        assert_eq!(parse_ports(b"[1,2]"), None);
    }

}
