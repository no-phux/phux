//! Wire primitive for `phux upgrade` (ADR-0032): ask the server to
//! graceful-upgrade itself in place.

/// What a server said when asked to graceful-upgrade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeAck {
    /// The server acked (or blinked) and is re-execing; panes survive.
    Upgrading,
    /// The server refused, with its reason.
    Refused(String),
    /// The server answered with a frame `upgrade` does not expect.
    Unexpected(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upgrade_reports_the_ack_and_surfaces_interleaved_degradation() {
        use crate::testkit::{ScriptSpec, ScriptedServer};

        let dir = tempfile::tempdir().expect("temp dir");
        let socket = dir.path().join("phux.sock");
        let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
        let spec = ScriptSpec::new().degradation_notice("satellite edge is unreachable: timed out");
        let server = tokio::spawn(async move { ScriptedServer::accept(&listener, spec).await });

        let mut conn = Connection::connect(&socket).await.expect("connect");
        let (ack, degradation) = upgrade(&mut conn, 1)
            .await
            .expect("scripted server answers");
        drop(conn);
        let _ = server.await.expect("scripted server task");

        assert_eq!(ack, UpgradeAck::Upgrading);
        assert!(!degradation.is_complete());
        assert_eq!(
            degradation.notices(),
            ["satellite edge is unreachable: timed out"]
        );
    }
}
