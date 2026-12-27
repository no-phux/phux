//! Scripted transports, and the write queue's bounds and fan-out under a blocked writer.

use super::*;

/// Scripted transport: pops the next result per connect call.
#[derive(Clone)]
pub(super) struct ScriptTransport {
    pub(super) script: Rc<RefCell<VecDeque<Result<ScriptConn, String>>>>,
    pub(super) calls: Rc<Cell<u32>>,
    pub(super) seen_tokens: Rc<RefCell<Vec<Option<String>>>>,
}

impl ScriptTransport {
    pub(super) fn new(script: Vec<Result<ScriptConn, String>>) -> Self {
        Self {
            script: Rc::new(RefCell::new(script.into())),
            calls: Rc::new(Cell::new(0)),
            seen_tokens: Rc::new(RefCell::new(Vec::new())),
        }
    }
}

/// Both test transports negotiate the same profile before splitting.
pub(super) struct TestConn<R, W> {
    reader: R,
    writer: W,
}

pub(super) type ScriptConn = TestConn<ScriptReader, ScriptWriter>;

pub(super) struct ScriptReader {
    closed: Option<tokio::sync::mpsc::Receiver<String>>,
}

pub(super) struct ScriptWriter {
    keepalive_error: Option<String>,
}

struct BlockedWriteReader {
    inbound: tokio::sync::mpsc::Receiver<Vec<u8>>,
}

struct BlockedWriteWriter {
    write_started: Arc<tokio::sync::Notify>,
    release_write: Arc<tokio::sync::Notify>,
    dropped: Arc<std::sync::atomic::AtomicBool>,
}

impl ScriptConn {
    /// A connection that stays up for the whole test.
    pub(super) const fn open_forever() -> Self {
        Self {
            reader: ScriptReader { closed: None },
            writer: ScriptWriter {
                keepalive_error: None,
            },
        }
    }

    /// A connection the test can drop by sending a reason.
    pub(super) fn closable() -> (tokio::sync::mpsc::Sender<String>, Self) {
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        let mut conn = Self::open_forever();
        conn.reader.closed = Some(rx);
        (tx, conn)
    }

    /// Never closes, but its keepalive reports the link dead.
    pub(super) fn keepalive_fails(reason: &str) -> Self {
        let mut conn = Self::open_forever();
        conn.writer.keepalive_error = Some(reason.to_owned());
        conn
    }
}

impl<R: LinkReader, W: LinkWriter + 'static> LinkConn for TestConn<R, W> {
    type Reader = R;
    type Writer = W;

    fn into_parts(self) -> (Self::Reader, Self::Writer) {
        (self.reader, self.writer)
    }
}

impl LinkReader for BlockedWriteReader {
    async fn recv_frame(&mut self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.inbound.recv().await)
    }
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "test writer implements the production async transport trait"
)]
impl LinkWriter for BlockedWriteWriter {
    async fn send_frame(&mut self, _frame: &[u8]) -> Result<(), String> {
        self.write_started.notify_waiters();
        self.release_write.notified().await;
        Ok(())
    }

    async fn keepalive(&mut self) -> Result<(), String> {
        Ok(())
    }
}

impl Drop for BlockedWriteWriter {
    fn drop(&mut self) {
        self.dropped
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl LinkReader for ScriptReader {
    async fn recv_frame(&mut self) -> Result<Option<Vec<u8>>, String> {
        match &mut self.closed {
            Some(rx) => rx.recv().await.map_or(Ok(None), Err),
            None => std::future::pending().await,
        }
    }
}

#[allow(
    clippy::unused_async_trait_impl,
    reason = "scripted test writer implements the production async transport trait"
)]
impl LinkWriter for ScriptWriter {
    async fn send_frame(&mut self, _frame: &[u8]) -> Result<(), String> {
        Ok(())
    }

    async fn keepalive(&mut self) -> Result<(), String> {
        self.keepalive_error.clone().map_or(Ok(()), Err)
    }
}
