//! The network and SSH transports against real listeners and stub programs.

use super::*;

/// The real network/SSH transport, dialing SSH through `ssh_program`.
pub(super) fn net_transport(ssh_program: impl Into<std::ffi::OsString>) -> NetLinkTransport {
    NetLinkTransport::new(
        ssh_program.into(),
        crate::hub::adopt::SatelliteAdopter::default(),
    )
}

fn loopback_ws(port: u16) -> DialSpec {
    DialSpec::Ws {
        url: format!("ws://127.0.0.1:{port}"),
        trust: CertTrust::SkipVerify,
        token_file: None,
        identity: None,
    }
}

/// Write an executable stub script and return its path.
pub(super) fn write_stub(dir: &std::path::Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-ssh");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write stub");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod stub");
    path
}

pub(super) fn ssh_entry() -> HubEntry {
    entry("ssh://me@devbox:2222", None, None)
}
