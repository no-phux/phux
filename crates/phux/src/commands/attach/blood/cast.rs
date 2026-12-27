//! The asciicast of an attach: every byte that the terminal got, with sizes and
//! marks. A write that fails ends the recording, which plays up to there.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

use phux_client::attach::AttachError;
use phux_record::MarkInbox;
use phux_record::cast::{CastHeader, CastVersion, CastWriter};
use phux_record::error::RecordError;

/// The version that other players read.
const VERSION: CastVersion = CastVersion::V2;
/// Blanks after the header, so that its `duration` can be written over them
/// at the end. For a day it takes 22.
const ROOM: usize = 32;

type Sink = CastWriter<Padded>;

/// A file whose first line gets [`ROOM`] blanks more.
struct Padded {
    file: BufWriter<File>,
    room: usize,
}

impl Write for Padded {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let end = bytes.iter().position(|byte| *byte == b'\n');
        let Some(end) = end.filter(|_| self.room > 0) else {
            return self.file.write(bytes);
        };
        let (header, rest) = bytes.split_at(end);
        self.file.write_all(header)?;
        self.file.write_all(&vec![b' '; self.room])?;
        self.room = 0;
        self.file.write_all(rest)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// A recording that goes on.
pub(super) struct Cast {
    /// Nothing, once a write failed or it is over.
    writer: Option<Sink>,
    failure: Option<String>,
    start: Instant,
    size: (u16, u16),
    header: String,
    /// Where `phux rec mark` leaves its marks.
    marks: Option<MarkInbox>,
}

fn terminal_size() -> Option<(u16, u16)> {
    let size = rustix::termios::tcgetwinsize(io::stdout()).ok()?;
    (size.ws_col > 0 && size.ws_row > 0).then_some((size.ws_col, size.ws_row))
}

/// No more than these of the environment: people share recordings.
fn environment() -> BTreeMap<String, String> {
    let all = ["TERM", "SHELL"].into_iter();
    all.filter_map(|name| Some((name.to_owned(), std::env::var(name).ok()?)))
        .collect()
}

fn failed(error: RecordError) -> AttachError {
    match error {
        RecordError::Io(error) => error.into(),
        other => io::Error::other(other.to_string()).into(),
    }
}

impl Cast {
    pub(super) fn create(path: &Path) -> Result<Self, AttachError> {
        let size = terminal_size().unwrap_or((80, 24));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let header = CastHeader {
            cols: size.0,
            rows: size.1,
            timestamp: now.ok().map(|since| since.as_secs()),
            idle_time_limit: None,
            command: None,
            title: None,
            env: environment(),
            theme: None,
        };
        // Written once elsewhere, for how long it is.
        let line = CastWriter::new(Vec::new(), &header, VERSION).and_then(CastWriter::finish);
        let line = String::from_utf8_lossy(&line.map_err(failed)?)
            .trim_end()
            .to_owned();
        let sink = Padded {
            file: BufWriter::new(File::create(path)?),
            room: ROOM,
        };
        Ok(Self {
            writer: Some(CastWriter::new(sink, &header, VERSION).map_err(failed)?),
            failure: None,
            start: Instant::now(),
            size,
            header: line,
            marks: MarkInbox::register().ok(),
        })
    }

    fn write(&mut self, event: impl FnOnce(&mut Sink) -> Result<(), RecordError>) {
        let Some(Err(error)) = self.writer.as_mut().map(event) else {
            return;
        };
        self.failure = Some(error.to_string());
        self.writer = None;
    }

    /// What the terminal got at `when`.
    pub(super) fn output(&mut self, when: Instant, bytes: &[u8]) {
        let at = when.saturating_duration_since(self.start);
        self.write(|writer| writer.output(at, bytes));
    }

    /// Records the terminal's size, if it is another now.
    pub(super) fn look_at_size(&mut self) {
        let Some(size) = terminal_size().filter(|size| *size != self.size) else {
            return;
        };
        self.size = size;
        let at = self.start.elapsed();
        self.write(|writer| writer.resize(at, size.0, size.1));
    }

    /// Records the marks that came.
    pub(super) fn look_for_marks(&mut self) {
        let Some(Ok(labels)) = self.marks.as_mut().map(MarkInbox::poll) else {
            self.marks = None;
            return;
        };
        for label in labels {
            let at = self.start.elapsed();
            self.write(|writer| writer.marker(at, &label));
        }
    }

    /// Writes what is left, and how long it was. Answers why it is not
    /// complete.
    pub(super) fn finish(mut self) -> Option<String> {
        let Some(writer) = self.writer.take() else {
            return self.failure.take();
        };
        let took = writer.elapsed_ms();
        let closed = writer.finish().map_err(failed);
        let closed = closed.and_then(|sink| Ok(self.write_duration(sink.file, took)?));
        closed.err().map(|error| error.to_string())
    }

    fn write_duration(&self, mut file: BufWriter<File>, took: u64) -> io::Result<()> {
        file.flush()?;
        let Some(open) = self.header.strip_suffix('}') else {
            return Ok(());
        };
        let line = format!("{open},\"duration\":{}.{:03}}}", took / 1000, took % 1000);
        // A pipe cannot be gone back in, and has all but the duration.
        if line.len() <= self.header.len() + ROOM && file.seek(SeekFrom::Start(0)).is_ok() {
            file.write_all(line.as_bytes())?;
        }
        file.flush()
    }
}
