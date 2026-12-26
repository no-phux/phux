//! A program of its own at the same socket as a client: JSON lines in and out.

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use bytes::{Buf as _, BytesMut};
use phux_core::block::CreatorName;
use phux_resource::creator::{FromCreator, MAX_LINE_BYTES, RefusedCode, ToCore, ToCreator};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::task::JoinHandle;

use super::host::{Host, Server};
use super::socket::{LAST_WITHIN, Reader};
use crate::creators::{ConnId, Line, Outgoing, Peer};

/// Programs at the door, whether registered yet or not.
const MAX_DOORS: usize = 32;

/// Why a connection is turned away.
struct Refusal {
    code: RefusedCode,
    why: String,
}

impl Refusal {
    fn new(code: RefusedCode, why: impl Into<String>) -> Self {
        Self {
            code,
            why: why.into(),
        }
    }
}

pub(super) async fn full(to: OwnedWriteHalf) {
    let refusal = Refusal::new(
        RefusedCode::Other,
        format!("{MAX_DOORS} creator programs are connected already"),
    );
    only(to, refusal).await;
}

/// Serve one program. Its first byte is already in `reader`.
pub(super) async fn serve(
    host: Host,
    reader: Reader,
    to: OwnedWriteHalf,
    deadline: tokio::time::Instant,
) {
    let (from, bytes) = reader.into_parts();
    let mut lines = Lines { from, bytes, at: 0 };
    let (line, outgoing) = Line::new();
    let read_by = Rc::new(Cell::new(None));
    let reader = Some((host.clone(), read_by.clone()));
    let mut writer = tokio::task::spawn_local(write(to, outgoing, reader));
    let first = tokio::time::timeout_at(deadline, lines.next()).await;
    let bytes = match first {
        Ok(Ok(Read::Line(bytes))) => bytes,
        Ok(Ok(Read::TooLong)) => {
            return refuse(line, writer, too_long()).await;
        }
        Ok(Ok(Read::End) | Err(_)) => {
            drop(line);
            return drain(&mut writer).await;
        }
        Err(_) => {
            let why = "the first line must arrive within 10 seconds";
            let refusal = Refusal::new(RefusedCode::Other, why);
            return refuse(line, writer, refusal).await;
        }
    };
    let (name, proven) = match registration(&bytes) {
        Ok(first) => first,
        Err(refusal) => return refuse(line, writer, refusal).await,
    };
    let admitted = host.with(|server, _| server.admit(&name, proven));
    if let Err(refusal) = admitted {
        return refuse(line, writer, refusal).await;
    }
    // No await between checking and taking the name: this thread cannot interleave
    // another door here.
    let id = host.with(|server, _| server.registry.connect(&name, Box::new(line)));
    read_by.set(Some(id));
    if !hear(&host, id, bytes).await {
        return finish(&host, id, writer).await;
    }
    listen(&host, id, &mut lines, &mut writer).await;
    finish(&host, id, writer).await;
}

/// Read and take lines until either end lets go.
async fn listen(host: &Host, id: ConnId, lines: &mut Lines, writer: &mut JoinHandle<()>) {
    loop {
        let read = tokio::select! {
            read = lines.next() => read,
            // The registry may have let go because the program does not read.
            // Waiting only on the next line would hold the socket open.
            () = host.gone(id) => return,
            _ = &mut *writer => return,
        };
        match read {
            Ok(Read::Line(bytes)) => {
                if !hear(host, id, bytes).await {
                    return;
                }
            }
            Ok(Read::TooLong) => {
                let refusal = too_long();
                host.with(|server, _| {
                    server
                        .registry
                        .turn_away(id, refusal.code, vec![refusal.why]);
                });
                return;
            }
            Ok(Read::End) | Err(_) => return,
        }
    }
}

/// Give one line to the registry, fairly with every other connection.
async fn hear(host: &Host, id: ConnId, bytes: Vec<u8>) -> bool {
    // Invalid UTF-8 is damaged JSON, not a reason to panic or to accept lossy text.
    match std::str::from_utf8(&bytes) {
        Ok(line) => host.with(|server, now| server.registry.hear_line(id, line, now)),
        Err(_) => host.with(|server, now| server.registry.hear_bad_line(id, bytes.len(), now)),
    }
    tokio::task::yield_now().await;
    host.takes_more(id).await
}

async fn finish(host: &Host, id: ConnId, mut writer: JoinHandle<()>) {
    host.with(|server, _| server.registry.disconnected(id));
    drain(&mut writer).await;
}

/// The registration envelope gives the door its name. The registry reads the
/// same line again and remains the only judge of the declaration itself.
fn registration(bytes: &[u8]) -> Result<(CreatorName, bool), Refusal> {
    let line = std::str::from_utf8(bytes)
        .map_err(|_| Refusal::new(RefusedCode::Declaration, "the first line is not UTF-8"))?;
    let read = ToCore::from_line(line).map_err(|error| {
        Refusal::new(
            RefusedCode::Declaration,
            format!("the first line must be creator_register: {error}"),
        )
    })?;
    let ToCore::Said(FromCreator::CreatorRegister { declaration, proof }) = read.message else {
        let why = "the first line must be creator_register";
        return Err(Refusal::new(RefusedCode::Declaration, why));
    };
    let name = declaration.get("name").and_then(serde_json::Value::as_str);
    let name = name.ok_or_else(|| {
        Refusal::new(
            RefusedCode::Name,
            "creator_register has no string declaration.name",
        )
    })?;
    let name = CreatorName::new(name)
        .map_err(|error| Refusal::new(RefusedCode::Name, format!("the creator name {error}")))?;
    Ok((name, proof.is_some()))
}

impl Server {
    pub(super) const fn take_door(&mut self) -> bool {
        if self.doors >= MAX_DOORS {
            return false;
        }
        self.doors += 1;
        true
    }

    pub(super) const fn leave_door(&mut self) {
        self.doors = self.doors.saturating_sub(1);
    }

    /// The rules a name at the door must meet, checked in the server's one step.
    fn admit(&self, name: &CreatorName, proven: bool) -> Result<(), Refusal> {
        // A built-in name is said as itself, even when it also begins with
        // `phux.`. The registry believes whatever name it is given.
        if self.registry.is_linked_name(name) {
            let why = format!("{name} belongs to a creator built into this server");
            return Err(Refusal::new(RefusedCode::Name, why));
        }
        if name.as_str().starts_with("phux.") {
            let why = format!("{name} is reserved for creators built into phux");
            return Err(Refusal::new(RefusedCode::Name, why));
        }
        // A live unproven name is taken even before its registration commits.
        // A lost proof does not lock the name: the registry gives a new one,
        // and that line can touch no block the old one still holds.
        if !proven && self.registry.has_program(name) {
            return Err(connected_already(name));
        }
        Ok(())
    }
}

fn connected_already(name: &CreatorName) -> Refusal {
    Refusal::new(
        RefusedCode::Name,
        format!("{name} is connected already; register with its proof"),
    )
}

fn too_long() -> Refusal {
    Refusal::new(
        RefusedCode::Other,
        format!("a line may be at most {MAX_LINE_BYTES} bytes"),
    )
}

async fn only(to: OwnedWriteHalf, refusal: Refusal) {
    let (line, outgoing) = Line::new();
    let writer = tokio::task::spawn_local(write(to, outgoing, None));
    refuse(line, writer, refusal).await;
}

async fn refuse(line: Line, mut writer: JoinHandle<()>, refusal: Refusal) {
    let _ = line.say(ToCreator::CreatorRefused {
        code: refusal.code,
        why: vec![refusal.why],
    });
    drop(line);
    drain(&mut writer).await;
}

/// Let everything already said reach the program, but never wait past the bound.
async fn drain(writer: &mut JoinHandle<()>) {
    // `listen` may already have polled this handle to completion.
    if writer.is_finished() {
        return;
    }
    if tokio::time::timeout(LAST_WITHIN, &mut *writer)
        .await
        .is_err()
    {
        writer.abort();
        drop(writer.await);
    }
}

async fn write(
    mut to: OwnedWriteHalf,
    mut outgoing: Outgoing,
    read_by: Option<(Host, Rc<Cell<Option<ConnId>>>)>,
) {
    while let Some(line) = outgoing.next().await {
        if to.write_all(line.as_bytes()).await.is_err() || to.write_all(b"\n").await.is_err() {
            return;
        }
        if let Some((host, id)) = &read_by
            && let Some(id) = id.get()
        {
            host.with(|server, now| server.registry.read_on(id, now));
        }
    }
    drop(to.shutdown().await);
}

/// What the bounded reader found.
enum Read {
    Line(Vec<u8>),
    TooLong,
    End,
}

/// Lines of at most `MAX_LINE_BYTES`, plus the one byte that proves one longer.
struct Lines {
    from: OwnedReadHalf,
    bytes: BytesMut,
    /// How far `bytes` has already been searched for a line end.
    at: usize,
}

impl Lines {
    async fn next(&mut self) -> io::Result<Read> {
        loop {
            if let Some(end) = self.bytes[self.at..].iter().position(|byte| *byte == b'\n') {
                let end = self.at + end;
                let line = self.bytes[..end].to_vec();
                self.bytes.advance(end + 1);
                self.at = 0;
                return Ok(Read::Line(line));
            }
            self.at = self.bytes.len();
            if self.bytes.len() > MAX_LINE_BYTES {
                return Ok(Read::TooLong);
            }
            let room = MAX_LINE_BYTES + 1 - self.bytes.len();
            let read = (&mut self.from)
                .take(room as u64)
                .read_buf(&mut self.bytes)
                .await?;
            if read == 0 {
                return Ok(Read::End);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bytes::BytesMut;
    use phux_resource::creator::MAX_LINE_BYTES;
    use tokio::io::AsyncWriteExt as _;

    use super::{Lines, Read};

    #[tokio::test]
    async fn a_line_of_8_mib_in_pieces_is_not_searched_again() -> std::io::Result<()> {
        let (mut writer, reader) = tokio::net::UnixStream::pair()?;
        let (from, _) = reader.into_split();
        let mut lines = Lines {
            from,
            bytes: BytesMut::new(),
            at: 0,
        };
        let write = async move {
            let piece = [b'x'; 1024];
            for _ in 0..MAX_LINE_BYTES / piece.len() {
                writer.write_all(&piece).await?;
            }
            writer.write_all(b"\n").await
        };
        let read = async {
            let started = Instant::now();
            let read = lines.next().await?;
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "searching from byte 0 each time"
            );
            let Read::Line(line) = read else {
                panic!("not a line: the pieces were not one line");
            };
            assert_eq!(line.len(), MAX_LINE_BYTES);
            assert!(line.iter().all(|byte| *byte == b'x'));
            assert_eq!(
                lines.at, 0,
                "a finished line leaves the search at the start"
            );
            Ok(())
        };
        let both = async { tokio::try_join!(write, read) };
        tokio::time::timeout(Duration::from_secs(2), both).await??;
        Ok(())
    }
}
