//! One connection between this computer and the server's, from its beginning
//! to its end.

use std::collections::VecDeque;
use std::time::Duration;

use bytes::Bytes;
use phux_client_runtime::control::forward::{Local, LocalStream, LocalTarget, dial};
use phux_protocol::v2 as wire;
use phux_protocol::v2::forward::{
    AT_ONCE, BYTES, CLOSE, MOST_BYTES, Named, Piece, READ, WRITE, read_came, sent_bytes,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, ReadHalf, WriteHalf};

use super::calls::{Calls, Failed};

/// How long what was typed here has to answer.
const DIALS: Duration = Duration::from_secs(10);

/// A connection on the server's side. Dropped, it is closed there.
struct There {
    calls: Calls,
    id: u64,
}

impl Drop for There {
    fn drop(&mut self) {
        // Nobody waits for the answer.
        drop(self.calls.call(CLOSE, &Named { id: self.id }));
    }
}

/// Somebody connected to a port there, which is to reach `to` here.
///
/// # Errors
///
/// Why it does not, in words for a person.
pub async fn to_here(calls: Calls, id: u64, to: LocalTarget) -> Result<(), String> {
    let there = There { calls, id };
    let label = to.label();
    let done = match tokio::time::timeout(DIALS, dial(&to)).await {
        Ok(Ok(Local::Tcp(stream))) => {
            // A key should not wait for the next one.
            drop(stream.set_nodelay(true));
            between(&there, stream).await
        }
        Ok(Ok(Local::Unix(stream))) => between(&there, stream).await,
        Ok(Err(why)) => Err(Failed::Refused(format!("cannot connect: {why}"))),
        Err(_) => {
            let within = DIALS.as_secs();
            Err(Failed::Refused(format!("no answer within {within} s")))
        }
    };
    match done {
        Err(Failed::Refused(why)) => Err(format!("{label}: {why}")),
        Err(Failed::Lost) | Ok(()) => Ok(()),
    }
}

/// Carry what `here` says to the connection `id`, and what comes back.
pub(super) async fn carry(calls: Calls, id: u64, here: impl LocalStream) -> Result<(), Failed> {
    between(&There { calls, id }, here).await
}

async fn between(there: &There, mut here: impl LocalStream) -> Result<(), Failed> {
    let (says, hears) = tokio::io::split(&mut here);
    let done = tokio::try_join!(come(there, hears), go(there, says)).map(|_| ());
    if done.is_err() {
        // What it said and nobody read would turn the end into a reset, which
        // on a Mac may never arrive.
        while matches!(here.try_read_now(&mut [0; 4096]), Ok(read) if read > 0) {}
    }
    // Its end came here by itself, which is no fault of the forward.
    match done {
        Err(Broken::Here) | Ok(()) => Ok(()),
        Err(Broken::There(why)) => Err(why),
    }
}

/// Which end broke.
enum Broken {
    Here,
    There(Failed),
}

impl From<std::io::Error> for Broken {
    fn from(_: std::io::Error) -> Self {
        Self::Here
    }
}

impl From<Failed> for Broken {
    fn from(why: Failed) -> Self {
        Self::There(why)
    }
}

/// What the server's side says. Some pieces are asked for ahead, so that a long
/// way there does not make it slow.
async fn come<S: LocalStream>(there: &There, mut to: WriteHalf<&mut S>) -> Result<(), Broken> {
    let mut asked = VecDeque::new();
    let mut at = 0;
    loop {
        while asked.len() < AT_ONCE {
            asked.push_back(there.calls.read(READ, &Named { id: there.id }));
        }
        let Some(next) = asked.pop_front() else {
            continue;
        };
        let piece = next.bytes().await?;
        let piece = read_came(&piece).filter(|piece| piece.at == at);
        let piece = piece.ok_or_else(|| Failed::nonsense("bytes are missing"))?;
        to.write_all(&piece.bytes).await?;
        at += piece.bytes.len() as u64;
        if piece.is_last {
            to.shutdown().await?;
            return Ok(());
        }
    }
}

/// What is said here.
async fn go<S: LocalStream>(there: &There, mut from: ReadHalf<&mut S>) -> Result<(), Broken> {
    let mut sent = VecDeque::new();
    let mut at = 0;
    let mut bytes = vec![0; MOST_BYTES];
    loop {
        let read = from.read(&mut bytes).await?;
        let piece = Piece {
            at,
            is_last: read == 0,
            bytes: Bytes::copy_from_slice(&bytes[..read]),
        };
        let args = wire::Opaque::new(BYTES, sent_bytes(there.id, &piece));
        sent.push_back(there.calls.call_with(WRITE, args));
        at += read as u64;
        // The rest is waited for once nothing more is said.
        let left = if piece.is_last { 0 } else { AT_ONCE - 1 };
        while sent.len() > left {
            let Some(first) = sent.pop_front() else {
                break;
            };
            first.get::<()>().await?;
        }
        if piece.is_last {
            return Ok(());
        }
    }
}
