//! Hears what the server says, a line at a time.

use std::os::fd::OwnedFd;

use thiserror::Error;
use tokio::io::AsyncReadExt as _;
use tokio::net::UnixStream;
use tokio::net::unix::OwnedReadHalf;

use super::hands::{self, Astray};
use super::words::{LONGEST, Named, ToEdge};

/// Room made for one read.
const AT_ONCE: usize = 16 * 1024;

/// Why the server can't be heard any more.
#[derive(Debug, Error)]
pub enum Deaf {
    /// It is gone, or has closed this.
    #[error("the server is gone")]
    Gone,
    /// A line has no end where it has to be.
    #[error("a line is longer than {LONGEST} bytes")]
    TooLong,
    /// A line can't be read.
    #[error("a line can't be read: {0}")]
    Unread(serde_json::Error),
    /// What came with a line is not what the line says.
    #[error(transparent)]
    Astray(#[from] Astray),
}

/// What was said, and what came with it.
#[derive(Debug)]
pub(super) enum Heard {
    Word(ToEdge, Option<OwnedFd>),
    /// It hands over a connection, which is closed. Only that one is refused.
    Refused(serde_json::Error),
}

pub(super) struct Lines {
    from: OwnedReadHalf,
    bytes: Vec<u8>,
    took: Option<u64>,
}

impl Lines {
    pub(super) const fn new(from: OwnedReadHalf) -> Self {
        Self {
            from,
            bytes: Vec::new(),
            took: None,
        }
    }

    /// The next line and what came with it. Nothing is lost when this is dropped
    /// while it waits.
    pub(super) async fn next(&mut self, hands: &UnixStream) -> Result<Heard, Deaf> {
        let line = self.line().await?;
        // One that comes with a line has to be taken whatever the line says, or
        // the next line would get it.
        let named = serde_json::from_slice::<Named>(&line).map_err(Deaf::Unread)?;
        let hand = match named.fd {
            Some(number) => {
                let fd = hands::take(hands, number)?;
                self.took = Some(number);
                Some(fd)
            }
            None => None,
        };
        match serde_json::from_slice(&line) {
            Ok(word) => Ok(Heard::Word(word, hand)),
            Err(why) if hand.is_some() && named.carry.is_some() => Ok(Heard::Refused(why)),
            Err(why) => Err(Deaf::Unread(why)),
        }
    }

    /// The number of the descriptor that came with the last line, once.
    pub(super) const fn took(&mut self) -> Option<u64> {
        self.took.take()
    }

    async fn line(&mut self) -> Result<Vec<u8>, Deaf> {
        let mut seen = 0;
        loop {
            if let Some(end) = self.bytes[seen..].iter().position(|byte| *byte == b'\n') {
                let rest = self.bytes.split_off(seen + end + 1);
                return Ok(std::mem::replace(&mut self.bytes, rest));
            }
            seen = self.bytes.len();
            let room = LONGEST.saturating_sub(seen);
            if room == 0 {
                return Err(Deaf::TooLong);
            }
            self.bytes.reserve(room.min(AT_ONCE));
            let mut from = (&mut self.from).take(room as u64);
            if !matches!(from.read_buf(&mut self.bytes).await, Ok(1..)) {
                return Err(Deaf::Gone);
            }
        }
    }
}
