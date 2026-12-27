//! The bounded link write queue and its writer task.

use super::{LINK_SEND_TIMEOUT, LinkWriter};

/// Put one frame on the wire, bounded by [`LINK_SEND_TIMEOUT`].
pub(super) async fn send_bounded<C: LinkWriter>(conn: &mut C, frame: &[u8]) -> Result<(), String> {
    tokio::time::timeout(LINK_SEND_TIMEOUT, conn.send_frame(frame))
        .await
        .unwrap_or_else(|_elapsed| {
            Err(format!(
                "write to satellite stalled for {}s",
                LINK_SEND_TIMEOUT.as_secs()
            ))
        })
}
