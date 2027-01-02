//! Writing that may be dropped halfway: the next call goes on from there.

use std::collections::VecDeque;
use std::time::Duration;

use bytes::{Buf as _, Bytes};
use tokio::io::AsyncWriteExt as _;

use super::{Io, LinkError, budgeted, failed, message_budget};

/// Frames that wait to be written, the oldest first.
#[derive(Debug, Default)]
pub(crate) struct Waits {
    frames: VecDeque<Bytes>,
    /// How much was taken that may not be on its way.
    unflushed: usize,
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
    /// Write all that waits. Each part of it has `stall` to be taken,
    /// and a long message of a WebSocket more.
    pub(crate) async fn write_waits(
        &mut self,
        waits: &mut Waits,
        stall: Duration,
    ) -> Result<(), LinkError> {
        match self {
            Self::Stream { writer, quic, .. } => {
                while let Some(frame) = waits.frames.front_mut() {
                    let written = budgeted(stall, writer.write(frame), LinkError::Write).await;
                    let written = match written {
                        Ok(written) => written,
                        Err(why) => return Err(failed(why, quic.as_ref()).await),
                    };
                    if written == 0 {
                        let zero = std::io::ErrorKind::WriteZero;
                        return Err(LinkError::Write(zero.into()));
                    }
                    waits.unflushed += written;
                    frame.advance(written);
                    if frame.is_empty() {
                        waits.frames.pop_front();
                    }
                }
                if waits.unflushed > 0 {
                    let flushed = budgeted(stall, writer.flush(), LinkError::Write).await;
                    if let Err(why) = flushed {
                        return Err(failed(why, quic.as_ref()).await);
                    }
                }
            }
            Self::Ws { writer, .. } => {
                // It takes whole messages, and a long one takes its time.
                let within = |len| message_budget(len).max(stall);
                while let Some(frame) = waits.frames.front() {
                    let len = waits.unflushed + frame.len();
                    budgeted(within(len), writer.feed(frame), LinkError::Ws).await?;
                    waits.unflushed = len;
                    waits.frames.pop_front();
                }
                if waits.unflushed > 0 {
                    let within = within(waits.unflushed);
                    budgeted(within, writer.flush(), LinkError::Ws).await?;
                }
            }
        }
        waits.unflushed = 0;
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
