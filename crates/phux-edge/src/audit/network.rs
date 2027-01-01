//! Keep provider output, arguments and machine policy contents out of the log.
use std::io;
use std::net::SocketAddr;

use phux_config::machine_policy::{MachinePolicy, NetworkPlugin};
use phux_protocol::wire::RemoteListenerTransport;

use super::{AuditActor, Kind, Outcome, Transport};

pub(crate) fn listener(
    policy: &MachinePolicy,
    transport: RemoteListenerTransport,
    addr: SocketAddr,
) -> io::Result<Option<&NetworkPlugin>> {
    let result = policy.listener(transport, addr);
    if result.is_err() {
        bind(transport, "machine_policy", false);
    }
    result
}

pub(crate) fn bind(transport: RemoteListenerTransport, route: &str, allowed: bool) {
    let (kind, outcome) = if allowed {
        (Kind::Command, Outcome::Allowed)
    } else {
        (Kind::CommandRefused, Outcome::Denied)
    };
    super::emit(
        kind,
        AuditActor::server(),
        "LISTEN",
        None,
        outcome,
        serde_json::json!({"transport":transport,"route":route}),
    );
}

pub(crate) fn ingress(
    policy: &MachinePolicy,
    transport: Transport,
    peer: SocketAddr,
) -> io::Result<()> {
    policy.address(true, Some(peer.ip())).inspect_err(|_| {
        super::refused(transport, peer.ip(), "machine_policy");
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit;
    use std::os::unix::fs::MetadataExt as _;

    #[test]
    fn managed_bind_and_peer_denials_have_distinct_records() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("policy.toml");
        std::fs::write(
            &path,
            "managed-by='private-manager'\n[network]\ndeny-transports=['quic']\nallow-ingress=[]",
        )?;
        let policy = MachinePolicy::read_from(&path, path.metadata()?.uid());
        let peer = SocketAddr::from(([192, 0, 2, 1], 443));
        audit::capture_for_test(dir.path(), audit::ROTATE_BYTES);
        bind(RemoteListenerTransport::Wss, "plugin", true);
        bind(RemoteListenerTransport::Wss, "plugin", false);
        assert!(listener(&policy, RemoteListenerTransport::Quic, peer).is_err());
        assert!(ingress(&policy, Transport::Wss, peer).is_err());
        audit::release_test_capture();
        let rows: Vec<_> = audit::read_records(dir.path())?
            .into_iter()
            .collect::<Result<_, _>>()
            .map_err(|e| io::Error::other(format!("unreadable record: {e:?}")))?;
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].outcome, Outcome::Allowed);
        assert_eq!(rows[1].outcome, Outcome::Denied);
        assert_eq!(rows[1].detail["route"], "plugin");
        assert_eq!(rows[2].detail["route"], "machine_policy");
        assert_eq!(rows[3].kind, Kind::ConnectionRefused);
        assert_eq!(rows[3].detail["reason"], "machine_policy");
        assert!(
            !std::fs::read_to_string(dir.path().join(audit::LOG_FILE))?.contains("private-manager")
        );
        assert_eq!(audit::verify_dir(dir.path())?.failure, None);
        Ok(())
    }
}
