//! Delegated agent credentials at the transport (ADR-0163 §5).
//!
//! `HELLO` carries no credential, so minting one opens an owner-only Unix
//! socket beside the server's; every connection accepted there acts as the
//! credential, `on_behalf_of` the launcher. This is attribution and least
//! privilege, not isolation: any process of the serving uid can reach the
//! owner socket. The socket closes on withdrawal, session deletion, expiry,
//! or server stop. A hot upgrade carries live credentials and their bound
//! sockets; a cold restart revokes them all and sweeps the stale files.

#[cfg(test)]
use crate::auth::ConnectionIdentity;

mod sockets;

#[cfg(doc)]
use sockets::DelegatedListener;

/// The identity a connection from `peer` has when it arrives on
/// `credential`'s socket.
#[cfg(test)]
pub(super) fn stamped_identity(
    peer: PeerIdentity,
    credential: &DelegatedCredential,
) -> ConnectionIdentity {
    let mut identity = ConnectionIdentity::from(peer);
    identity.credential = Some(stamp(credential));
    identity
}

#[cfg(test)]
mod tests;
