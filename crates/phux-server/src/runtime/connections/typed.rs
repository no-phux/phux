//! Typed-input streams (`HELLO_OK.TYPED_STREAM`, `docs/protocol.md#handshake`).
//!
//! Each connection counts the `INPUT_KEY` and `INPUT_PASTE` frames its read
//! loop takes, under a token it hands the client. A client that redials after
//! a drop names that token in its next `HELLO` and learns exactly how many
//! arrived, so it resends only the rest. Reading the count fences the old
//! connection: a frame of that link still in flight is dropped unread, never
//! written after the count was given. One server process keeps the tokens, so
//! a restarted server knows none of them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// How long a closed connection's count stays readable.
const KEEP_CLOSED: Duration = Duration::from_secs(60);

/// Frames taken, and whether a later connection read the count and so
/// ended this one.
#[derive(Debug, Default)]
pub(crate) struct Counter {
    taken: u64,
    fenced: bool,
}

/// One connection's typed input. The read loop holds `counter` while it
/// dispatches a typed frame, so the count a resume reads includes every
/// frame already on its way to a pane.
#[derive(Debug, Default)]
pub(crate) struct Typed {
    counter: tokio::sync::Mutex<Counter>,
    token: OnceLock<[u8; 16]>,
}

pub(crate) type TypedStream = Arc<Typed>;

/// A typed frame of a connection a later one fenced: drop it unread.
#[derive(Debug)]
pub(super) struct Fenced;

/// Count `framed` if it is typed. Hold the guard until it is dispatched.
pub(super) async fn admit<'a>(
    stream: &'a TypedStream,
    framed: &[u8],
) -> Result<Option<tokio::sync::MutexGuard<'a, Counter>>, Fenced> {
    if !is_typed(framed) {
        return Ok(None);
    }
    take(stream).await.map(Some).ok_or(Fenced)
}

/// Whether a framed message is one this count covers.
fn is_typed(framed: &[u8]) -> bool {
    use phux_protocol::wire::frame::{TYPE_INPUT_KEY, TYPE_INPUT_PASTE};
    matches!(
        framed.get(phux_protocol::wire::LENGTH_PREFIX_LEN),
        Some(&(TYPE_INPUT_KEY | TYPE_INPUT_PASTE))
    )
}

/// Take one typed frame: `None` when a later connection fenced this one and
/// the frame must be dropped. Hold the guard until the frame is dispatched.
async fn take(stream: &TypedStream) -> Option<tokio::sync::MutexGuard<'_, Counter>> {
    let mut counter = stream.counter.lock().await;
    if counter.fenced {
        return None;
    }
    counter.taken += 1;
    Some(counter)
}

/// Every connection's stream, by token.
#[derive(Clone, Debug, Default)]
pub(crate) struct TypedStreams(Arc<Mutex<HashMap<[u8; 16], Entry>>>);

#[derive(Debug)]
struct Entry {
    stream: TypedStream,
    closed: Option<Instant>,
}

impl TypedStreams {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<[u8; 16], Entry>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Issue `stream` a token; `None` when no random bytes were to be had,
    /// which the client takes as a server that keeps no count.
    pub(super) fn open(&self, stream: &TypedStream) -> Option<[u8; 16]> {
        let mut token = [0; 16];
        getrandom::fill(&mut token).ok()?;
        stream.token.set(token).ok()?;
        let now = Instant::now();
        let entry = Entry {
            stream: Arc::clone(stream),
            closed: None,
        };
        let mut entries = self.entries();
        entries.retain(|_, entry| {
            entry
                .closed
                .is_none_or(|at| now.duration_since(at) < KEEP_CLOSED)
        });
        entries.insert(token, entry);
        drop(entries);
        Some(token)
    }

    /// `stream`'s connection ended; its count stays readable a while.
    pub(super) fn close(&self, stream: &TypedStream) {
        let Some(token) = stream.token.get() else {
            return;
        };
        if let Some(entry) = self.entries().get_mut(token) {
            entry.closed = Some(Instant::now());
        }
    }

    /// Fence the connection `token` names and return how many typed frames
    /// it took. `None` for a token this process never issued or let go.
    pub(super) async fn resume(&self, token: [u8; 16]) -> Option<u64> {
        let stream = self.entries().remove(&token)?.stream;
        let mut counter = stream.counter.lock().await;
        counter.fenced = true;
        Some(counter.taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_resume_reads_the_count_once_and_fences_the_old_connection() -> Result<(), String> {
        let streams = TypedStreams::default();
        let old = TypedStream::default();
        let token = streams.open(&old).ok_or("no token")?;
        drop(take(&old).await.ok_or("fenced too soon")?);
        drop(take(&old).await.ok_or("fenced too soon")?);

        assert_eq!(streams.resume(token).await, Some(2));
        assert!(
            take(&old).await.is_none(),
            "a straggler after the count lands"
        );
        assert_eq!(streams.resume(token).await, None, "a count is read once");
        assert_eq!(streams.resume([7; 16]).await, None);
        Ok(())
    }
}
