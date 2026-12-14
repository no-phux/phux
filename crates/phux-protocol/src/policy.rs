//! Transport-derived peer identity and the QUIC ALPN tokens
//! (`docs/remote.md#who-can-connect`). None of these types are encoded on the wire;
//! policy logic lives in `phux-server`.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

/// Identity of a peer from transport metadata; not every field is available
/// on every transport.
#[derive(Debug, Clone, Serialize, Deserialize, Hash, Eq, PartialEq)]
pub struct PeerIdentity {
    /// Operating-system user id of the peer process.
    pub uid: u32,
    /// Operating-system process id of the peer process, when available.
    pub pid: Option<u32>,
    /// Filesystem path to the peer executable, when available.
    pub exe_path: Option<String>,
    /// Optional attestation key from an MCP host or other verified consumer.
    pub mcp_host_key: Option<String>,
    /// Transport type that carried this connection.
    pub transport: TransportType,
    /// Network source address, when applicable.
    pub source_addr: Option<IpAddr>,
}

/// ALPN protocol id for the QUIC transport (`docs/remote.md#who-can-connect`). Both
/// ends must offer it exactly, so a non-phux QUIC client never reaches the
/// frame layer.
pub const QUIC_ALPN: &[u8] = b"phux-quic/1";

/// ALPN protocol id for the relay connector leg. The ALPN alone
/// tells it from consumer connections on the same listener, so it MUST never
/// equal [`QUIC_ALPN`].
pub const QUIC_RELAY_ALPN: &[u8] = b"phux-relay/1";

/// ALPN protocol id for workload enrollment on a QUIC listener.
///
/// See `docs/remote.md#pairing-with-a-link` and ADR-0154. A connection that
/// negotiates it carries one enrollment exchange ([`crate::enroll`]) and no
/// phux frame, so it MUST never equal [`QUIC_ALPN`].
pub const ENROLL_ALPN: &[u8] = b"phux-enroll/1";

/// ALPN protocol id for a direct iroh connection, dialed by the server's
/// endpoint id (`docs/remote.md#direct-device-connections`).
///
/// Every stream on it carries an end-to-end TLS session pinned to the
/// server's CA, which offers [`QUIC_ALPN`] or [`ENROLL_ALPN`] inside, as a
/// relayed stream does. It MUST never equal any other phux ALPN.
pub const IROH_ALPN: &[u8] = b"phux-iroh/1";

/// ALPN protocol id for a satellite's outbound link to its hub.
///
/// See `docs/remote.md#linking-machines` and ADR-0182. The satellite dials
/// and presents its satellite credential; the hub then opens bidirectional
/// streams, each one phux connection with the hub as the client. It MUST
/// never equal any other phux ALPN: the ALPN alone decides the role.
pub const SATELLITE_ALPN: &[u8] = b"phux-satellite/1";

/// ALPN protocol id for a satellite's mail and claims on its hub.
///
/// See `docs/agents.md#mail-and-path-claims`. The satellite dials with its
/// satellite credential and opens one bidirectional stream per call: one
/// work-store request line, answered with one reply line, against the hub's
/// store and in the satellite's own name. It carries no phux frame and
/// grants no terminal, so it MUST never equal any other phux ALPN.
pub const COORD_ALPN: &[u8] = b"phux-coord/1";

/// ALPN protocol id for the terminal-free share channel.
///
/// A share credential, or a satellite credential with a positive full-join
/// marker, dials the hub's existing QUIC listener under this token. The
/// connection carries one JSON request line and one reply line per stream
/// and no phux frame, so it MUST never equal any other phux ALPN. The ALPN
/// alone decides the role: a share credential is refused on every other token.
pub const SHARE_ALPN: &[u8] = b"phux-share/1";

/// Transport classification for peer identity.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Hash, Eq, PartialEq)]
pub enum TransportType {
    /// Unix domain socket (local machine).
    UnixSocket,
    /// Tunnelled over an existing SSH connection.
    SshTunnel,
    /// QUIC direct connection.
    Quic,
    /// WebSocket upgrade (browser or proxy).
    WebSocket,
    /// WebTransport session (HTTP/3 over QUIC). Legacy: the server no
    /// longer has a WebTransport listener, so it never stamps this; kept so
    /// the variant and its encoding stay stable for older peers.
    WebTransport,
    /// Loopback / same-process.
    Localhost,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpn_tokens_are_pinned_and_distinct() {
        // Wire constants: changing either byte string is a breaking change
        // for every deployed peer, so an accidental edit must fail loudly.
        assert_eq!(QUIC_ALPN, b"phux-quic/1");
        assert_eq!(QUIC_RELAY_ALPN, b"phux-relay/1");
        assert_eq!(ENROLL_ALPN, b"phux-enroll/1");
        assert_ne!(ENROLL_ALPN, QUIC_ALPN);
        assert_ne!(ENROLL_ALPN, QUIC_RELAY_ALPN);
        assert_eq!(SATELLITE_ALPN, b"phux-satellite/1");
        assert_eq!(COORD_ALPN, b"phux-coord/1");
        assert_eq!(SHARE_ALPN, b"phux-share/1");
        for other in [QUIC_ALPN, QUIC_RELAY_ALPN, ENROLL_ALPN] {
            assert_ne!(SATELLITE_ALPN, other);
            assert_ne!(COORD_ALPN, other);
            assert_ne!(SHARE_ALPN, other);
        }
        assert_ne!(COORD_ALPN, SATELLITE_ALPN);
        assert_ne!(SHARE_ALPN, SATELLITE_ALPN);
        assert_ne!(SHARE_ALPN, COORD_ALPN);
        assert_ne!(
            QUIC_ALPN, QUIC_RELAY_ALPN,
            "the relay connector leg must never reuse the consumer ALPN \
             (ADR-0051 invariant 7)"
        );
    }
}
