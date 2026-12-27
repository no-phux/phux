//! The connection to the server.
//!
//! Lines go out in order, and never more than there is credit for. Pictures
//! wait beside them, each only as the newest of its kind, so nothing that is
//! typed or answered waits for more than one of them.

use std::path::Path;

use phux_resource::creator::{
    CallFailed, FromCreator, MAX_LINE_BYTES, Ready, RefusedCode, ToCore, ToCreator,
};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::OwnedReadHalf;
use tokio::sync::mpsc;

/// Why there is no connection.
#[derive(Debug)]
pub(crate) enum NoDoor {
    /// Nobody answers. It may come back.
    Away(String),
    /// The server says no.
    Refused(RefusedCode, String),
}

impl From<std::io::Error> for NoDoor {
    fn from(why: std::io::Error) -> Self {
        Self::Away(why.to_string())
    }
}

/// A registered creator's end of a connection.
#[derive(Debug)]
pub(crate) struct Door {
    from: Lines,
    to: mpsc::Sender<String>,
    credit: u64,
    /// What could not go out yet.
    waiting: std::collections::VecDeque<String>,
}

#[derive(Debug)]
struct Lines {
    from: BufReader<OwnedReadHalf>,
    line: Vec<u8>,
}

impl Lines {
    /// The next line. Being left half way loses nothing.
    async fn next(&mut self) -> Result<String, NoDoor> {
        let room = u64::try_from(MAX_LINE_BYTES + 1 - self.line.len()).unwrap_or(0);
        (&mut self.from)
            .take(room)
            .read_until(b'\n', &mut self.line)
            .await?;
        if self.line.pop() != Some(b'\n') {
            return Err(NoDoor::Away("the server hung up".to_owned()));
        }
        let line = std::mem::take(&mut self.line);
        String::from_utf8(line).map_err(|why| NoDoor::Away(why.to_string()))
    }
}

impl Door {
    /// Connect and register, with the proof of the last time if there is one.
    pub(crate) async fn open(
        socket: &Path,
        register: FromCreator,
    ) -> Result<(Self, Ready), NoDoor> {
        let (from, mut to) = UnixStream::connect(socket).await?.into_split();
        let mut from = Lines {
            from: BufReader::new(from),
            line: Vec::new(),
        };
        let first = line(&ToCore::Said(register)).unwrap_or_default();
        to.write_all(format!("{first}\n").as_bytes()).await?;
        let ready = loop {
            match heard(&from.next().await?) {
                Some(ToCreator::CreatorReady(ready)) => break ready,
                Some(ToCreator::CreatorRefused { code, why }) => {
                    return Err(NoDoor::Refused(code, why.join("; ")));
                }
                _ => {}
            }
        };
        // One picture may be on its way while the next is made.
        let (send, mut lines) = mpsc::channel::<String>(1);
        tokio::task::spawn_local(async move {
            while let Some(line) = lines.recv().await {
                let line = line.as_bytes();
                if to.write_all(line).await.is_err() || to.write_all(b"\n").await.is_err() {
                    return;
                }
            }
        });
        let door = Self {
            from,
            to: send,
            credit: ready.limits.credit,
            waiting: std::collections::VecDeque::new(),
        };
        Ok((door, ready))
    }

    /// Say this once there is room for it, after all that was said before.
    pub(crate) fn say(&mut self, said: &ToCore) {
        self.waiting.extend(line(said));
    }

    /// Whether everything said has gone out, so that there is room for a
    /// picture.
    pub(crate) fn is_free(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Send what there is room for, and hear the next message. `None` once
    /// something went out.
    pub(crate) async fn next(&mut self) -> Result<Option<ToCreator>, NoDoor> {
        let cost = self.waiting.front().map(|line| line.len() as u64);
        let goes = cost.is_some_and(|cost| cost <= self.credit);
        tokio::select! {
            line = self.from.next() => {
                let heard = heard(&line?);
                if let Some(ToCreator::Credit { bytes }) = heard {
                    self.credit = self.credit.saturating_add(bytes);
                    return Ok(None);
                }
                Ok(heard)
            }
            room = self.to.reserve(), if goes => {
                let gone = |_| NoDoor::Away("the server hung up".to_owned());
                let room = room.map_err(gone)?;
                if let Some(line) = self.waiting.pop_front() {
                    self.credit -= line.len() as u64;
                    room.send(line);
                }
                Ok(None)
            }
        }
    }
}

/// A message that this build does not know is passed over.
fn heard(line: &str) -> Option<ToCreator> {
    match ToCreator::from_line(line) {
        Ok(read) => Some(read.message),
        Err(why) => {
            tracing::warn!(%why, "the server said something unknown");
            None
        }
    }
}

/// What is too large for a line. Whoever asked for it hears that instead.
fn line(said: &ToCore) -> Option<String> {
    let why = match said.to_line() {
        Ok(line) => return Some(line),
        Err(why) => why,
    };
    let ToCore::Said(FromCreator::BlockResult { request, .. }) = said else {
        tracing::error!(%why, "a message cannot be said");
        return None;
    };
    let why = "that is too large to send".to_owned();
    let answer = Err(CallFailed::Failed { why }).into();
    let request = *request;
    line(&ToCore::Said(FromCreator::BlockResult { request, answer }))
}
