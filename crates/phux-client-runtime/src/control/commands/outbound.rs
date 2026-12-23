//! Encoded frames retain private delivery fences until the shared drain.

use super::super::{ControlPlane, FrameKind, PrivateUploadDestination, encode};

/// Private payloads keep their admission identity until the transport drain.
#[derive(Debug)]
pub(in crate::control) enum OutboundFrame {
    Ordinary(Vec<u8>),
    Typed(super::super::typed::Typed),
    Private {
        bytes: Vec<u8>,
        destination: PrivateUploadDestination,
        transfer_id: Option<u64>,
    },
}

impl OutboundFrame {
    const fn bytes_len(&self) -> usize {
        match self {
            Self::Ordinary(bytes) | Self::Private { bytes, .. } => bytes.len(),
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

    /// Every still-admitted encoded frame, in send order. Private destinations
    /// are revalidated here, under the control lock, before bytes leave the plane.
    pub fn take_outbound(&mut self) -> Vec<Vec<u8>> {
        self.flush_typed_resend();
        let mut frames = Vec::with_capacity(self.outbound.len());
        while !self.outbound.is_empty() {
            for frame in std::mem::take(&mut self.outbound) {
                match frame {
                    OutboundFrame::Ordinary(bytes) => frames.push(bytes),
                    OutboundFrame::Typed(typed) => frames.push(self.sent_typed(typed)),
                    OutboundFrame::Private {
                        bytes,
                        destination,
                        transfer_id,
                    } => {
                        if !self.validate_private_frame(&destination, transfer_id) {
                            continue;
                        }
                        // Upload chunks have a transfer id. Only the final path
                        // paste consumes a position in the server's typed stream.
                        if transfer_id.is_none() {
                            self.sent_private_paste();
                        }
                        frames.push(bytes);
                    }
                }
            }
            // A refused private chunk releases the upload queue. Drain the
            // next admitted chunk too, rather than waiting for a reply to bytes
            // that were never sent.
            self.queue_next_upload();
        }
        frames
    }

    pub(in crate::control) fn queue_private_frame(
        &mut self,
        frame: &FrameKind,
        destination: PrivateUploadDestination,
        transfer_id: Option<u64>,
    ) {
        self.outbound.push(OutboundFrame::Private {
            bytes: encode(frame),
            destination,
            transfer_id,
        });
    }
}
