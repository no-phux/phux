//! The bytes of one connection, from the network to the server and back.
//!
//! One message is held in each direction, and the next one is read when that is
//! written. So whoever is slow is slow for themselves alone, and the server's own
//! rules say how long it puts up with that.

use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::time::Duration;

use bytes::BytesMut;
use phux_protocol::wire::frame::{MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::sockopt;
use tokio::net::UnixStream;
use tokio::net::unix::OwnedReadHalf;
use tokio::sync::oneshot;

use super::record::Record;
use crate::policy::Revocation;
use crate::transport::last::{LAST_WITHIN, linger};
use crate::transport::{FrameAssembler, FrameReader, FrameWriter, UdsWriter};

/// What the system may hold of it in each direction. An answer to a key waits
/// behind all that is in there.
const HOLDS: usize = 32 * 1024;

/// How often to look whether the server has hung up on somebody who reads
/// nothing. There is no other sign of that while a message can't be written.
const LOOKS: Duration = Duration::from_millis(500);

/// The two ends of a connection that only these two processes have.
///
/// # Errors
///
/// No descriptor is free.
pub(super) fn pair() -> io::Result<(UnixStream, OwnedFd)> {
    let (ours, theirs) = std::os::unix::net::UnixStream::pair()?;
    for end in [&ours, &theirs] {
        end.set_nonblocking(true)?;
        sockopt::set_socket_send_buffer_size(end, HOLDS)?;
    }
    Ok((UnixStream::from_std(ours)?, theirs.into()))
}

/// Whole messages off a local connection.
pub(super) struct Frames {
    from: OwnedReadHalf,
    frames: FrameAssembler,
}

impl Frames {
    /// What comes behind `had`, which somebody else has read.
    pub(super) fn behind(from: OwnedReadHalf, had: &[u8]) -> Self {
        let frames = FrameAssembler::behind(had);
        Self { from, frames }
    }
}

impl FrameReader for Frames {
    async fn read_frame_capped(&mut self, most: u32) -> io::Result<Option<BytesMut>> {
        self.frames.read_frame_capped(&mut self.from, most).await
    }
}

/// Carry it until one side hangs up, or `ends` says that it has to go. From then
/// on nothing more of it comes in, and it gets what the server still says.
pub(super) async fn carry<R: FrameReader, W: FrameWriter>(
    mut reader: R,
    mut to: W,
    server: UnixStream,
    (record, ends): (&Record, oneshot::Receiver<Revocation>),
) {
    let (from, into) = server.into_split();
    let mut from = Frames::behind(from, &[]);
    {
        let mut out = std::pin::pin!(outward(&mut from, &mut to, record));
        let is_over = tokio::select! {
            _ = &mut out => true,
            () = inward(&mut reader, into, record) => false,
            Ok(_) = ends => false,
        };
        // The server hangs up once it has said the last.
        if !is_over && tokio::time::timeout(LAST_WITHIN, out).await.is_err() {
            return;
        }
    }
    if matches!(
        tokio::time::timeout(LAST_WITHIN, to.close()).await,
        Ok(Ok(()))
    ) {
        linger(&mut reader).await;
    }
}

/// Until the client is done. Dropping `into` then tells the server.
async fn inward<R: FrameReader>(
    reader: &mut R,
    into: tokio::net::unix::OwnedWriteHalf,
    record: &Record,
) {
    let mut into = UdsWriter::from(into);
    // Before it said hello it may send no more than that takes.
    let mut most = MAX_PRE_HELLO_FRAME_LEN;
    while let Ok(Some(frame)) = reader.read_frame_capped(most).await {
        most = MAX_FRAME_LEN;
        if !record.holds().await {
            return;
        }
        if into.write_frame(&frame).await.is_err() {
            // The server has hung up, and what it said last is on its way.
            return std::future::pending().await;
        }
    }
}

async fn outward<W: FrameWriter>(from: &mut Frames, to: &mut W, record: &Record) -> io::Result<()> {
    while let Some(frame) = from.read_frame_capped(MAX_FRAME_LEN).await? {
        // It may be the last that the server says, so it goes out all the same.
        record.holds().await;
        let write = async {
            to.write_frame(&frame).await?;
            to.flush().await
        };
        tokio::select! {
            biased;
            written = write => written?,
            () = is_left(&from.from) => return Err(io::ErrorKind::TimedOut.into()),
        }
    }
    Ok(())
}

/// Once the server has hung up, and the client had its time to read the rest.
async fn is_left(from: &OwnedReadHalf) {
    loop {
        tokio::time::sleep(LOOKS).await;
        let server: &UnixStream = from.as_ref();
        let mut asked = [PollFd::from_borrowed_fd(server.as_fd(), PollFlags::empty())];
        // A hangup is told without asking for it.
        let now = Timespec::default();
        let is_told = poll(&mut asked, Some(&now)).is_ok_and(|ready| ready > 0);
        if is_told && asked[0].revents().contains(PollFlags::HUP) {
            return tokio::time::sleep(LAST_WITHIN).await;
        }
    }
}
