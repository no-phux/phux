//! The last that a connection hears.

use std::time::Duration;

use bytes::BytesMut;
use phux_protocol::v2::server::Detached;
use phux_protocol::wire::frame::DetachReason;

use super::{FrameReader, FrameWriter};

/// How long the other side has to read it, and then to hang up.
pub const LAST_WITHIN: Duration = Duration::from_secs(2);

/// The end of a connection, in words.
#[must_use]
pub fn over(reason: Option<DetachReason>, message: &str) -> BytesMut {
    let mut last = BytesMut::new();
    let over = Detached {
        reason: reason.map(|reason| reason as u8),
        message: Some(message.to_owned()),
    };
    drop(over.encode(&mut last));
    last
}

/// Write the last that a connection hears, which may be nothing.
pub async fn say_last<R: FrameReader, W: FrameWriter>(mut to: W, reader: &mut R, last: BytesMut) {
    let say = async {
        if !last.is_empty() {
            to.write_frame(&last).await?;
            to.flush().await?;
        }
        to.close().await
    };
    if matches!(tokio::time::timeout(LAST_WITHIN, say).await, Ok(Ok(()))) {
        linger(reader).await;
    }
}

/// Wait for the other side to hang up. A network connection that ends before
/// takes with it what was written last.
pub async fn linger<R: FrameReader>(reader: &mut R) {
    drop(tokio::time::timeout(LAST_WITHIN, reader.drain()).await);
}
