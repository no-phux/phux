//! Framed send and receive on a [`Session`]: write failures and inbound
//! decode.

use bytes::Bytes;
use futures_util::FutureExt;
use phux_client_core::newer_server::read_undecodable_frame;
use phux_protocol::caps::BootstrapLimits;
use phux_protocol::wire::frame::FrameKind;
use phux_protocol::wire::framing::{self, FramingError};

use super::{Session, SessionError};
use crate::handshake::encode;

impl Session {
    /// Encode `frame` and write it to the server.
    ///
    /// # Errors
    ///
    /// The write failure.
    pub async fn send(&mut self, frame: &FrameKind) -> Result<(), SessionError> {
        let sent = self.link.write_frame(&encode(frame)).await;
        self.note_write(sent.map_err(SessionError::from))
    }

    /// Record a write that failed on a closed peer, then pass the result on.
    pub(super) fn note_write(
        &mut self,
        result: Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        if let Err(SessionError::Io(error)) = &result
            && matches!(
                error.kind(),
                std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
            )
        {
            self.write_hit_closed_peer = true;
        }
        result
    }

    /// Read the next frame from the server.
    ///
    /// On WebSocket the read also ping/pong probes an idle peer, so one
    /// that stops answering surfaces as [`SessionError::Disconnected`]. A
    /// framing violation is answered with `ERROR { FRAME_TOO_LARGE }`
    /// (best-effort) before [`SessionError::Framing`] is returned.
    ///
    /// # Errors
    ///
    /// [`SessionError::Disconnected`] on a clean close; transport, framing,
    /// and decode failures otherwise.
    pub async fn recv(&mut self) -> Result<FrameKind, SessionError> {
        let result = self.recv_frame().await;
        if let Err(SessionError::Framing(violation)) = &result {
            self.answer_framing_violation(*violation).await;
        }
        result
    }

    async fn recv_frame(&mut self) -> Result<FrameKind, SessionError> {
        let limits = self.limits();
        loop {
            if let Some(frame) = self.inbound.pop_front() {
                match decode_frame(&frame, limits)? {
                    Some(frame) => return Ok(frame),
                    None => continue,
                }
            }
            let batch = self.link.read_frames().await;
            self.queue_inbound(batch)?;
        }
    }

    /// A frame that is already available without waiting, or `Ok(None)`,
    /// so a loop can drain a burst into one paint. Framing violations are
    /// answered as in [`Self::recv`], without blocking.
    ///
    /// # Errors
    ///
    /// As [`Self::recv`]; a clean close is reported by the next `recv`.
    pub fn try_recv(&mut self) -> Result<Option<FrameKind>, SessionError> {
        let result = self.try_recv_frame();
        if let Err(SessionError::Framing(violation)) = &result {
            let _ = self.answer_framing_violation(*violation).now_or_never();
        }
        result
    }

    fn try_recv_frame(&mut self) -> Result<Option<FrameKind>, SessionError> {
        let limits = self.limits();
        if self.inbound.is_empty() {
            let frames = self.link.try_read_frames()?;
            self.inbound
                .extend(frames.into_iter().filter(|frame| !frame.is_empty()));
        }
        while let Some(frame) = self.inbound.pop_front() {
            if let Some(frame) = decode_frame(&frame, limits)? {
                return Ok(Some(frame));
            }
        }
        Ok(None)
    }

    /// Queue a read batch's frames; a clean close is a disconnect. Empty
    /// frames are WebSocket proof-of-life and carry nothing.
    fn queue_inbound(
        &mut self,
        batch: Result<Option<Vec<Bytes>>, crate::connection::io::LinkError>,
    ) -> Result<(), SessionError> {
        let frames = batch?.ok_or(SessionError::Disconnected)?;
        self.inbound
            .extend(frames.into_iter().filter(|frame| !frame.is_empty()));
        Ok(())
    }

    /// Framing (`docs/protocol.md#framing`): send `ERROR { FRAME_TOO_LARGE }` before the caller drops
    /// the connection. Best-effort: a vanished peer cannot fail the close.
    pub(super) async fn answer_framing_violation(&mut self, violation: FramingError) {
        let goodbye = encode(&framing::frame_too_large_error(violation));
        let _ = self.link.write_frame(&goodbye).await;
    }
}

/// Decode one complete, length-checked frame under `limits`.
///
/// A frame carrying a value this build does not define (a newer 1.x
/// server's) reads as [`read_undecodable_frame`] says: a correlated reply
/// becomes an `ERROR` that settles its request, and anything else is logged
/// and skipped (`Ok(None)`). Malformed bytes are a protocol error.
pub(super) fn decode_frame(
    frame: &[u8],
    limits: BootstrapLimits,
) -> Result<Option<FrameKind>, SessionError> {
    let error = match FrameKind::decode_with_limits(frame, limits) {
        Ok((decoded, _rest)) => return Ok(Some(decoded)),
        Err(error) => error,
    };
    let fallback = read_undecodable_frame(frame, error).map_err(|error| {
        SessionError::Protocol(format!("server sent undecodable frame: {error:?}"))
    })?;
    if fallback.is_none() {
        tracing::warn!("skipping a server frame this build cannot read");
    }
    Ok(fallback)
}
