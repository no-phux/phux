use crate::transport::{AcceptErrorDisposition, Incoming, WS_REJECTION_WARN_INTERVAL};
use tracing::{debug, error, warn};

/// A probe that hung up before accept (Darwin's `getpeereid` answers
/// ENOTCONN) is not a failure; anything else is typically transient (EMFILE,
/// ECONNABORTED).
fn log_accept_error(transport: &'static str, err: &std::io::Error) {
    if err.kind() == std::io::ErrorKind::NotConnected {
        debug!(transport, "peer left before accept");
    } else {
        error!(error = %err, "accept failed");
    }
}

/// Write down that a connection was not taken. Whether that was its peer's
/// fault, and not this computer's.
pub(crate) fn note_accept_error<L: Incoming>(listener: &L, err: &std::io::Error) -> bool {
    match listener.accept_error_disposition(err) {
        AcceptErrorDisposition::Default => {
            log_accept_error(listener.kind(), err);
            false
        }
        AcceptErrorDisposition::PeerRejected {
            stage,
            source_ip,
            warn_suppressed,
        } => {
            if stage == "pairing_authentication" {
                crate::audit::refused(
                    crate::audit::Transport::of(listener.transport_type()),
                    source_ip,
                    stage,
                );
            }
            // WARN is rate-limited so a peer cannot flood logs.
            debug!(
                transport = listener.kind(),
                stage,
                %source_ip,
                "peer connection rejected"
            );
            if let Some(suppressed_count) = warn_suppressed {
                warn!(
                    transport = listener.kind(),
                    stage,
                    %source_ip,
                    suppressed_count,
                    interval_seconds = WS_REJECTION_WARN_INTERVAL.as_secs(),
                    "peer connection rejections observed"
                );
            }
            true
        }
    }
}
