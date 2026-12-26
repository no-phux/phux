//! Writing that may be dropped halfway: the next call goes on from there.

use std::collections::VecDeque;
use std::time::Duration;

use bytes::{Buf as _, Bytes};
use tokio::io::AsyncWriteExt as _;

use super::{Io, LinkError, budgeted, refused_or};

/// Frames that wait to be written, the oldest first.
#[derive(Debug, Default)]
pub(crate) struct Waits {
    frames: VecDeque<Bytes>,
    /// What was taken may not be on its way.
    unflushed: bool,
}

impl Waits {
    pub(crate) fn push(&mut self, frame: Bytes) {
        self.frames.push_back(frame);
    }

    /// How many bytes wait.
    pub(crate) fn bytes(&self) -> usize {
        self.frames.iter().map(Bytes::len).sum()
    }
}

impl Io {
    /// Write all that waits. Each part of it has `stall` to be taken.
    pub(crate) async fn write_waits(
        &mut self,
        waits: &mut Waits,
        stall: Duration,
    ) -> Result<(), LinkError> {
        match self {
            Self::Stream { writer, quic, .. } => {
                while let Some(frame) = waits.frames.front_mut() {
                    let written = budgeted(stall, writer.write(frame), LinkError::Write).await;
                    let written = written.map_err(|why| refused_or(why, quic.as_ref()))?;
                    if written == 0 {
                        let zero = std::io::ErrorKind::WriteZero;
                        return Err(LinkError::Write(zero.into()));
                    }
                    waits.unflushed = true;
                    frame.advance(written);
                    if frame.is_empty() {
                        waits.frames.pop_front();
                    }
                }
                if waits.unflushed {
                    let flushed = budgeted(stall, writer.flush(), LinkError::Write).await;
                    flushed.map_err(|why| refused_or(why, quic.as_ref()))?;
                }
            }
            Self::Ws { writer, .. } => {
                while let Some(frame) = waits.frames.front() {
                    budgeted(stall, writer.feed(frame), LinkError::Ws).await?;
                    waits.unflushed = true;
                    waits.frames.pop_front();
                }
                if waits.unflushed {
                    budgeted(stall, writer.flush(), LinkError::Ws).await?;
                }
            }
        }
        waits.unflushed = false;
        Ok(())
    }

    /// How much of a frame is here that is not all here. No WebSocket says.
    pub(crate) fn partial(&self) -> usize {
        match self {
            Self::Stream { pending, .. } => pending.len(),
            Self::Ws { .. } => 0,
        }
    }
}
