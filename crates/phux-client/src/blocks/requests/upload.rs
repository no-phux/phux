//! A file on its way to the machine, a piece at a time.

use bytes::Bytes;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{MAX_PUT, PUT_PIECE, Put, put_bytes};
use phux_protocol::wire::frame::FileUploadAck;
use sha2::{Digest as _, Sha256};

use super::files::upload_ack;
use crate::blocks::link::LinkError;

/// A file on its way to the server. The piece that has no answer can be sent again,
/// also on another connection: the server knows one that it has already.
#[derive(Debug)]
pub struct Upload {
    id: [u8; 16],
    extension: String,
    data: Bytes,
    sha256: [u8; 32],
    /// The next byte to send.
    at: usize,
    /// The most bytes of one piece.
    most: usize,
}

impl Upload {
    /// A file with this extension, without its dot.
    #[must_use]
    pub fn new(extension: String, data: Bytes) -> Self {
        Self {
            id: *uuid::Uuid::new_v4().as_bytes(),
            extension,
            sha256: Sha256::digest(&data).into(),
            data,
            at: 0,
            most: MAX_PUT,
        }
    }

    /// In pieces of at most `most` bytes: what is typed meanwhile waits behind
    /// a piece on a slow line.
    #[must_use]
    pub fn in_pieces_of(self, most: usize) -> Self {
        let most = most.clamp(1, MAX_PUT);
        Self { most, ..self }
    }

    /// The piece to send now.
    #[must_use]
    pub fn piece(&self) -> Put {
        let end = self.data.len().min(self.at + self.most);
        Put {
            upload_id: self.id,
            offset: self.at as u64,
            extension: self.extension.clone(),
            data: self.data.slice(self.at..end),
            sha256: (end == self.data.len()).then_some(self.sha256),
        }
    }

    /// The same, as the arguments of `PUT`.
    #[must_use]
    pub fn asks(&self) -> wire::Opaque {
        wire::Opaque::new(PUT_PIECE, put_bytes(&self.piece()))
    }

    /// Take the answer of `PUT` to [`Self::asks`]. The path, once all of it is
    /// there.
    ///
    /// # Errors
    ///
    /// The server refuses it, or answers something else.
    pub fn answered(&mut self, answer: &wire::Opaque) -> Result<Option<String>, LinkError> {
        self.went(upload_ack(answer)?)
    }

    /// The same for an answer that was read.
    ///
    /// # Errors
    ///
    /// The answer does not fit what was sent.
    pub fn went(&mut self, ack: FileUploadAck) -> Result<Option<String>, LinkError> {
        let next = usize::try_from(ack.next_offset).unwrap_or(usize::MAX);
        match ack.path {
            Some(path) if next == self.data.len() => Ok(Some(path)),
            None if (self.at + 1..self.data.len()).contains(&next) => {
                self.at = next;
                Ok(None)
            }
            _ => {
                let why = "the server's answer does not fit what was sent";
                Err(LinkError::Nonsense(why.to_owned()))
            }
        }
    }
}
