//! The connection under a QUIC-family link: quinn, or a direct iroh
//! connection, closed when the link is dropped.

use std::sync::atomic::{AtomicBool, Ordering};

use phux_dial::DialError;
use phux_dial::quic::QuicDial;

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
        ended: phux_dial::quic::Ended,
        /// What was dialed, to ask why if it ends before the server says anything.
        plan: Box<QuicDial>,
        /// Whether the server said anything.
        heard: AtomicBool,
        /// Whether a relay splices this end-to-end session, so that the
        /// connection's address is the relay's.
        relayed: bool,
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
                relayed,
                ..
            } => {
                let addr = connection.remote_address();
                if *relayed {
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

    /// The server said something, so it took this client.
    pub(super) fn heard(&self) {
        match self {
            Self::Quinn { heard, .. } => heard.store(true, Ordering::Relaxed),
            #[cfg(feature = "iroh")]
            Self::Iroh(_) => {}
        }
    }

    /// The refusal that a client which was slow to read did not get to see
    /// ([`phux_dial::quic::Ended::asks_again`]).
    pub(super) async fn unheard_refusal(&self) -> Option<DialError> {
        match self {
            Self::Quinn {
                ended, plan, heard, ..
            } if !heard.load(Ordering::Relaxed) => ended.asks_again(plan).await,
            Self::Quinn { .. } => None,
            #[cfg(feature = "iroh")]
            Self::Iroh(_) => None,
        }
    }

    /// How the connection was closed, as a dial error, once it has been.
    pub(super) fn close_error(&self) -> Option<DialError> {
        match self {
            Self::Quinn { ended, .. } => ended.why(),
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
