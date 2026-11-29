//! The TCP ports a Terminal's process tree listens on: the server-owned
//! `phux.ports/v1` record (`docs/building.md#which-ports-a-pane-listens-on`),
//! read once or followed by `phux watch` as `ports_changed`.

use std::path::Path;

pub use phux_core::process::{ListeningPort, PortFamily, PortsRecord};
use phux_protocol::ids::ResourceId;
pub use phux_protocol::wire::frame::RESOURCE_PORTS_KEY;
use phux_protocol::wire::frame::Scope;

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::state::Degradation;

/// The listening sockets in a `phux.ports/v1` value; `None` when it does
/// not parse.
#[must_use]
pub fn parse_ports(bytes: &[u8]) -> Option<Vec<ListeningPort>> {
    serde_json::from_slice::<PortsRecord>(bytes)
        .ok()
        .map(|record| record.ports)
}

/// Read `terminal`'s ports on `conn` with `request_id`.
///
/// `None` when the server has no answer: no sample yet, a platform it
/// cannot ask, an older server, or a refused read. `Some(vec![])` is a
/// tree that listens on nothing. A refusal, and any degradation the server
/// pushed meanwhile, is added to `notices`.
///
/// # Errors
///
/// [`AttachError`] on a transport failure.
pub async fn read_ports_on(
    conn: &mut Connection,
    terminal: &ResourceId,
    request_id: u32,
    notices: &mut Vec<String>,
) -> Result<Option<Vec<ListeningPort>>, AttachError> {
    let (answer, interleaved) = conn
        .request_metadata(
            request_id,
            Scope::Resource(terminal.clone()),
            RESOURCE_PORTS_KEY.to_owned(),
        )
        .await?
        .into_parts();
    notices.extend_from_slice(Degradation::from_interleaved(&interleaved).notices());
    match answer {
        Ok(value) => Ok(value.as_deref().and_then(parse_ports)),
        Err(refusal) => {
            notices.push(format!("ports: {refusal}"));
            Ok(None)
        }
    }
}

/// One terminal's ports read on its own connection, with what the read
/// could not see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortsRead {
    /// As [`read_ports_on`] answers.
    pub ports: Option<Vec<ListeningPort>>,
    /// Degradation and refusal notices.
    pub unreachable: Vec<String>,
}

/// Read `terminal`'s ports over a fresh connection to `socket`, as
/// [`read_ports_on`] does.
///
/// # Errors
///
/// [`AttachError`] on a connect or transport failure.
pub async fn read_ports(socket: &Path, terminal: &ResourceId) -> Result<PortsRead, AttachError> {
    let mut conn = Connection::connect(socket).await?;
    let mut unreachable = Vec::new();
    let ports = read_ports_on(&mut conn, terminal, 1, &mut unreachable).await?;
    Ok(PortsRead { ports, unreachable })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests")]
mod tests {
    use super::*;
    use crate::testkit::{ScriptSpec, serve_one};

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
