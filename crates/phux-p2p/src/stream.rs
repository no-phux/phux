//! One stream of a connection, as Tokio reads and writes it.

use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use bytes::{Buf as _, Bytes};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc;

use crate::driver::{Command, Hold};

/// What waits here to be sent before a writer has to wait.
const ROOM: usize = 256 * 1024;

/// The most that goes out in one frame. Small enough that a key's answer does
/// not stand behind much on a slow way.
pub(crate) const FRAME: usize = 16 * 1024;

/// The peer ended the stream with a code of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the other side reset the stream ({0})")]
pub struct Reset(pub u16);

impl Reset {
    /// The reset behind an I/O error, if that is what it was.
    #[must_use]
    pub fn of(error: &io::Error) -> Option<Self> {
        error.get_ref()?.downcast_ref().copied()
    }
}

/// Why nothing more comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// The peer sent all it had.
    Finished,
    /// The peer reset it.
    Reset(u16),
    /// The connection is gone.
    Lost,
}

/// What the driver and the stream's owner share.
#[derive(Debug, Default)]
pub(crate) struct State {
    pub(crate) incoming: VecDeque<Bytes>,
    pub(crate) end: Option<End>,
    /// Read since the driver last told the peer.
    pub(crate) read: u64,
    pub(crate) outgoing: VecDeque<Bytes>,
    pub(crate) waiting: usize,
    /// The owner sends no more.
    pub(crate) finish: bool,
    /// The owner wants it reset with this code.
    pub(crate) reset: Option<u16>,
    /// The owner let go of it: what comes is thrown away.
    pub(crate) dropped: bool,
    /// The driver was told that something changed, and has not looked yet.
    told: bool,
    reader: Option<Waker>,
    writer: Option<Waker>,
}

impl State {
    pub(crate) fn wake_reader(&mut self) {
        if let Some(waker) = self.reader.take() {
            waker.wake();
        }
    }
    pub(crate) fn wake_writer(&mut self) {
        if let Some(waker) = self.writer.take() {
            waker.wake();
        }
    }
    /// Takes what came, or not if nobody is there to read it.
    pub(crate) fn came(&mut self, data: &[u8]) -> bool {
        if !self.dropped {
            self.incoming.push_back(Bytes::copy_from_slice(data));
            self.wake_reader();
        }
        !self.dropped
    }
    /// The driver looks now: the next change is worth telling again.
    pub(crate) const fn seen(&mut self) {
        self.told = false;
    }
    pub(crate) fn ended(&mut self, end: End) {
        self.end.get_or_insert(end);
        if end != End::Finished {
            self.outgoing.clear();
            self.waiting = 0;
        }
        self.wake_reader();
        self.wake_writer();
    }
}

pub(crate) type Shared = Arc<Mutex<State>>;

pub(crate) fn lock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A stream in both directions. Dropping it sends what is written and finishes.
#[derive(Debug)]
pub struct Stream {
    state: Shared,
    key: (u64, u16),
    driver: mpsc::UnboundedSender<Command>,
    hold: Arc<Hold>,
}

impl Stream {
    pub(crate) const fn new(
        state: Shared,
        key: (u64, u16),
        driver: mpsc::UnboundedSender<Command>,
        hold: Arc<Hold>,
    ) -> Self {
        Self {
            state,
            key,
            driver,
            hold,
        }
    }

    /// The id of the computer at the other end.
    #[must_use]
    pub fn peer(&self) -> [u8; 32] {
        self.hold.peer()
    }

    /// End it in both directions and tell the peer `code`.
    pub fn reset(self, code: u16) {
        lock(&self.state).reset = Some(code);
    }

    fn tell(&self, state: &mut State) {
        if !std::mem::replace(&mut state.told, true) {
            let _ = self.driver.send(Command::Touched(self.key));
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let mut state = lock(&self.state);
        state.finish = true;
        state.dropped = true;
        state.read += state
            .incoming
            .drain(..)
            .map(|b| b.len() as u64)
            .sum::<u64>();
        self.tell(&mut state);
        drop(state);
    }
}

fn broken(end: End) -> io::Error {
    match end {
        End::Reset(code) => io::Error::new(io::ErrorKind::ConnectionReset, Reset(code)),
        End::Finished | End::Lost => {
            io::Error::new(io::ErrorKind::ConnectionAborted, "the connection ended")
        }
    }
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut state = lock(&self.state);
        if let Some(front) = state.incoming.front_mut() {
            let len = front.len().min(out.remaining());
            out.put_slice(&front[..len]);
            front.advance(len);
            if front.is_empty() {
                state.incoming.pop_front();
            }
            state.read += len as u64;
            self.tell(&mut state);
            return Poll::Ready(Ok(()));
        }
        match state.end {
            Some(End::Finished) => Poll::Ready(Ok(())),
            Some(end) => Poll::Ready(Err(broken(end))),
            None => {
                state.reader = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut state = lock(&self.state);
        if let Some(end @ (End::Reset(_) | End::Lost)) = state.end {
            return Poll::Ready(Err(broken(end)));
        }
        if state.finish {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        let len = data.len().min(ROOM.saturating_sub(state.waiting));
        if len == 0 && !data.is_empty() {
            state.writer = Some(cx.waker().clone());
            return Poll::Pending;
        }
        for frame in data[..len].chunks(FRAME) {
            state.outgoing.push_back(Bytes::copy_from_slice(frame));
        }
        state.waiting += len;
        self.tell(&mut state);
        drop(state);
        Poll::Ready(Ok(len))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut state = lock(&self.state);
        state.finish = true;
        self.tell(&mut state);
        drop(state);
        Poll::Ready(Ok(()))
    }
}
