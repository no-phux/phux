//! The last that a connection hears.

use std::time::Duration;

use bytes::BytesMut;
use phux_protocol::v2::server::Detached;
use phux_protocol::wire::frame::DetachReason;
use phux_protocol::wire::framing::split_frame;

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

/// Write the last that a connection hears, which may be nothing. Each frame goes
/// alone: a 1.x app on a WebSocket reads one in a message and no more.
pub async fn say_last<R: FrameReader, W: FrameWriter>(
    mut to: W,
    reader: &mut R,
    mut last: BytesMut,
) {
    let say = async {
        while let Ok(Some(frame)) = split_frame(&mut last) {
            to.write_frame(&frame).await?;
        }
        to.flush().await?;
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
