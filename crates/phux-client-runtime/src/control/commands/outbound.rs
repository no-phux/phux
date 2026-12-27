//! What waits for the shared drain, in send order.

use super::super::ControlPlane;

#[derive(Debug)]
pub(in crate::control) enum OutboundFrame {
    Ordinary(Vec<u8>),
    Typed(super::super::typed::Typed),
}

impl OutboundFrame {
    const fn bytes_len(&self) -> usize {
        match self {
            Self::Ordinary(bytes) => bytes.len(),
            Self::Typed(typed) => typed.bytes_len(),
        }
    }
}

impl ControlPlane {
    /// Bytes currently queued for the wire without draining any of them.
    #[must_use]
    pub(crate) fn outbound_bytes(&self) -> usize {
        self.outbound.iter().map(OutboundFrame::bytes_len).sum()
    }

    /// Every encoded frame, in send order.
    pub fn take_outbound(&mut self) -> Vec<Vec<u8>> {
        self.flush_typed_resend();
        let mut frames = Vec::with_capacity(self.outbound.len());
        for frame in std::mem::take(&mut self.outbound) {
            match frame {
                OutboundFrame::Ordinary(bytes) => frames.push(bytes),
                OutboundFrame::Typed(typed) => frames.push(self.sent_typed(typed)),
            }
        }
        frames
    }
}
