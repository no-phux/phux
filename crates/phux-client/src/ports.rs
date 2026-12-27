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

    /// [`read_ports_on`] over a fresh connection, with its notices.
    async fn read_ports(
        socket: &std::path::Path,
        terminal: &ResourceId,
    ) -> Result<PortsRead, AttachError> {
        let mut conn = Connection::connect(socket).await?;
        let mut unreachable = Vec::new();
        let ports = read_ports_on(&mut conn, terminal, 1, &mut unreachable).await?;
        Ok(PortsRead { ports, unreachable })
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

    #[tokio::test]
    async fn the_record_is_read_and_its_absence_is_no_answer() {
        for (value, expected) in [
            (
                Some(
                    br#"{"ports":[{"port":80,"address":"0.0.0.0","family":"ipv4","pid":1}]}"#
                        .to_vec(),
                ),
                Some(80),
            ),
            (None, None),
        ] {
            let dir = tempfile::tempdir().expect("temp dir");
            let spec = ScriptSpec::new().metadata(move |_, key| {
                (key == RESOURCE_PORTS_KEY).then(|| value.clone()).flatten()
            });
            let (socket, server) = serve_one(dir.path(), spec);
            let read = read_ports(&socket, &ResourceId::local(7))
                .await
                .expect("read");
            server.await.expect("scripted server");
            assert_eq!(
                read.ports.map(|ports| ports[0].port),
                expected,
                "a present record's first port, or no answer"
            );
            assert!(read.unreachable.is_empty(), "{:?}", read.unreachable);
        }
    }

    #[tokio::test]
    async fn a_refused_read_is_no_answer_with_a_notice() {
        let dir = tempfile::tempdir().expect("temp dir");
        let spec = ScriptSpec::new().refuse_metadata(
            phux_protocol::wire::frame::ErrorCode::PermissionDenied,
            "not yours",
        );
        let (socket, server) = serve_one(dir.path(), spec);
        let read = read_ports(&socket, &ResourceId::local(7))
            .await
            .expect("read");
        server.await.expect("scripted server");
        assert_eq!(read.ports, None);
        assert!(
            read.unreachable
                .iter()
                .any(|notice| notice.starts_with("ports: ") && notice.contains("not yours")),
            "{:?}",
            read.unreachable
        );
    }
}
