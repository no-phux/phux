//! Split access to an established byte stream's independent halves.

use bytes::{Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncWrite};

use super::read::{failed, read_stream_frames};
use super::{ChildLink, LinkError, QuicLink, write_stream_batch};

pub(super) async fn read_frames(
    reader: &mut Box<dyn AsyncRead + Unpin + Send + Sync>,
    pending: &mut BytesMut,
    quic: Option<&QuicLink>,
    child: &mut Option<Box<ChildLink>>,
) -> Result<Option<Vec<Bytes>>, LinkError> {
    let frames = read_stream_frames(reader, pending, quic).await?;
    match (frames, child.as_deref_mut()) {
        // A bridge that carried the session and closed is a lost
        // connection, a socket's EOF, so the caller reconnects
        // (an ssh lane closes when its network does). One that
        // closed before any frame failed to start: say why.
        (None, Some(child)) if child.carried => {
            let reason = child.closed().await;
            tracing::info!(%reason, "the stdio bridge closed");
            Ok(None)
        }
        (None, Some(child)) => Err(LinkError::Read(child.closed().await)),
        (Some(frames), Some(child)) => {
            child.carried = true;
            Ok(Some(frames))
        }
        (frames, None) => Ok(frames),
    }
}

/// Read half of a byte-stream lane, borrowed apart from its writer.
pub(crate) struct StreamRead<'a> {
    reader: &'a mut Box<dyn AsyncRead + Unpin + Send + Sync>,
    pending: &'a mut BytesMut,
    quic: Option<&'a QuicLink>,
    child: &'a mut Option<Box<ChildLink>>,
}

/// Write half of a byte-stream lane, borrowed apart from its reader.
pub(crate) struct StreamWrite<'a> {
    writer: &'a mut Box<dyn AsyncWrite + Unpin + Send + Sync>,
    quic: Option<&'a QuicLink>,
}

pub(super) fn split<'a>(
    reader: &'a mut Box<dyn AsyncRead + Unpin + Send + Sync>,
    writer: &'a mut Box<dyn AsyncWrite + Unpin + Send + Sync>,
    pending: &'a mut BytesMut,
    quic: Option<&'a QuicLink>,
    child: &'a mut Option<Box<ChildLink>>,
) -> (StreamRead<'a>, StreamWrite<'a>) {
    (
        StreamRead {
            reader,
            pending,
            quic,
            child,
        },
        StreamWrite { writer, quic },
    )
}

impl StreamRead<'_> {
    /// The next bounded inbound batch, cancel-safe while a write is pinned.
    pub(crate) async fn read_frames(&mut self) -> Result<Option<Vec<Bytes>>, LinkError> {
        read_frames(self.reader, self.pending, self.quic, self.child).await
    }
}

impl StreamWrite<'_> {
    /// The whole batch, budgeted by the existing stream write rules.
    pub(crate) async fn write_batch<F: AsRef<[u8]>>(
        &mut self,
        frames: &[F],
    ) -> Result<(), LinkError> {
        match write_stream_batch(self.writer.as_mut(), frames).await {
            Err(error) => Err(failed(error, self.quic).await),
            written => written,
        }
    }
}
