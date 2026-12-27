//! How a device reaches a listening [`OldServer`]: with its certificate
//! pinned, and a client certificate of its own, as the iPhone app does.
//! `it` and `session` share it.

use phux_client_runtime::{Target, TlsClientIdentity};
use phux_old_server::{OldServer, Pairing};

/// `target` as that device dials it.
pub(crate) fn known(
    server: &OldServer,
    pairing: Pairing,
    scopes: &[&str],
    mut target: Target,
) -> Target {
    let device = server.device(scopes).unwrap();
    "old".clone_into(&mut target.name);
    target.cert_fingerprint = Some(pairing.leaf);
    target.authority.ca = Some(pairing.authority);
    target.client_identity = TlsClientIdentity::PemFiles {
        certificate: device.certificate,
        private_key: device.private_key,
    };
    target
}

/// `server` over QUIC, for a device that may do what `scopes` say.
pub(crate) fn quic(server: &OldServer, scopes: &[&str]) -> Target {
    let pairing = server.pair().unwrap();
    let target = Target::quic(pairing.quic.to_string());
    known(server, pairing, scopes, target)
}

/// What `phux pair` lets a person's device do.
pub(crate) const FULL: &[&str] = &["*@global"];
