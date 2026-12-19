//! The connection under a QUIC-family link: quinn, or a direct iroh
//! connection, closed when the link is dropped.

use phux_dial::DialError;

/// The application-close reason a client's QUIC teardown sends.
const CLOSE_REASON: &[u8] = b"session closed";

/// A QUIC link's connection state, closed when the link is dropped so the
/// server reaps the consumer at once rather than at its idle timeout.
#[derive(Debug)]
pub(crate) enum QuicLink {
    /// A quinn connection to a QUIC listener or through a relay.
    Quinn {
        endpoint: quinn::Endpoint,
        connection: quinn::Connection,
        /// Whether the connection may carry per-Terminal streams: a plain
        /// QUIC stream, not an end-to-end session a relay splices
        /// (docs/protocol.md#quic-stream-routing, "Relay": such a consumer
        /// stays on the single-stream shape).
        terminal_streams: bool,
    },
    /// A direct iroh connection, carrying one end-to-end session.
    #[cfg(feature = "iroh")]
    Iroh(phux_dial::iroh::IrohLink),
}

impl QuicLink {
    pub(super) fn check_rebind(&self) -> std::io::Result<()> {
        let policy = phux_dial::network::MachinePolicy::read();
        match self {
            Self::Quinn {
                connection,
                terminal_streams,
                ..
            } => {
                let addr = connection.remote_address();
                if !terminal_streams {
                    policy.relay(addr)?;
                }
                policy.transport("quic", None)?;
                policy.address(false, Some(addr.ip()))
            }
            #[cfg(feature = "iroh")]
            Self::Iroh(_) => policy.opaque("iroh", false),
        }
    }

    pub(super) fn close(&self) {
        match self {
            Self::Quinn { connection, .. } => {
                connection.close(quinn::VarInt::from_u32(0), CLOSE_REASON);
            }
            #[cfg(feature = "iroh")]
            Self::Iroh(link) => link.connection.close(0_u32.into(), CLOSE_REASON),
        }
    }

    /// The connection's smoothed round-trip estimate.
    #[cfg_attr(
        not(feature = "iroh"),
        expect(
            clippy::unnecessary_wraps,
            reason = "an iroh path may have no estimate yet"
        )
    )]
    pub(super) fn rtt(&self) -> Option<std::time::Duration> {
        match self {
            Self::Quinn { connection, .. } => Some(connection.rtt()),
            #[cfg(feature = "iroh")]
            Self::Iroh(link) => link.rtt(),
        }
    }

    /// How the connection was closed, as a dial error, once it has been.
    pub(super) fn close_error(&self) -> Option<DialError> {
        match self {
            Self::Quinn { connection, .. } => connection
                .close_reason()
                .map(|reason| phux_dial::quic::close_error(&reason)),
            #[cfg(feature = "iroh")]
            Self::Iroh(link) => link
                .connection
                .close_reason()
                .map(|reason| phux_dial::iroh::close_error(&reason)),
        }
    }
}

impl Drop for QuicLink {
    fn drop(&mut self) {
        self.close();
    }
}
