//! The `phux --rec` session tee: an asciicast of the client's own
//! composited output, byte-for-byte what the glass received.
//!
//! It sits upstream of `StdoutSink`'s backlog drop, so backpressure loses
//! frames on screen but not in the recording.
//!
//! Nothing here may kill the session or write to stderr: a write failure
//! latches one `tracing::warn!` and goes silent, leaving a playable prefix.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::os::fd::AsFd;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use phux_record::cast::{CastHeader, CastVersion, CastWriter};
use phux_record::error::RecordError;

use super::outcome::AttachError;

/// Trailing whitespace reserved after the header line so `finish` can
/// rewrite it in place with `,"duration":...` (22 bytes for a day).
const HEADER_SLACK: usize = 32;

/// How the recorder learns the outer terminal's size (boxed so the
/// `Rc<RefCell<_>>` the driver holds needs no extra type parameter).
type SizeProbe = Box<dyn FnMut() -> Option<(u16, u16)>>;

/// The controlling TTY's size, or `None` when stdout is not a terminal
/// (one ioctl per frame flush).
fn tty_winsize() -> Option<(u16, u16)> {
    let stdout = io::stdout();
    let size = rustix::termios::tcgetwinsize(stdout.as_fd()).ok()?;
    (size.ws_col > 0 && size.ws_row > 0).then_some((size.ws_col, size.ws_row))
}

/// The environment asciinema records: just these two, since a recording is
/// shareable and a full `environ` dump leaks tokens.
fn recorded_env() -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for key in ["TERM", "SHELL"] {
        if let Ok(value) = std::env::var(key) {
            env.insert(key.to_owned(), value);
        }
    }
    env
}

/// Recording failures collapse onto [`AttachError::Io`].
fn record_err(err: RecordError) -> AttachError {
    match err {
        RecordError::Io(inner) => AttachError::Io(inner),
        other => AttachError::Io(io::Error::other(other.to_string())),
    }
}

/// Pads the header line with trailing spaces so `finish` can seek back and
/// overwrite it with the `duration` key (known only at the end) instead of
/// rewriting the whole file. JSON readers ignore the whitespace.
struct SlackPad<W: Write> {
    inner: W,
    /// Spaces still owed before the header line's newline. Zero once the
    /// header is on disk, after which this type is a pure pass-through.
    slack: usize,
}

impl<W: Write> SlackPad<W> {
    const fn new(inner: W, slack: usize) -> Self {
        Self { inner, slack }
    }

    fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: Write> Write for SlackPad<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.slack > 0
            && let Some(at) = buf.iter().position(|byte| *byte == b'\n')
        {
            let (head, tail) = buf.split_at(at);
            self.inner.write_all(head)?;
            self.inner.write_all(&vec![b' '; self.slack])?;
            self.slack = 0;
            self.inner.write_all(tail)?;
            return Ok(buf.len());
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// A live session recording. Generic only so tests can use an in-memory
/// (or failing) sink; `Seek` lets `finish` rewrite the header in place.
pub struct SessionRecorder<W: Write + Seek = BufWriter<File>> {
    /// `None` once the recording has been abandoned (a latched write failure)
    /// or consumed by [`SessionRecorder::finish_in_place`].
    writer: Option<CastWriter<SlackPad<W>>>,
    /// Wall clock the event timestamps are measured from.
    start: Instant,
    /// The last size written into the cast; the comparison base for
    /// [`SessionRecorder::poll_resize`].
    dims: (u16, u16),
    /// The first write that failed, so the `tracing::warn!` fires once and
    /// never again on a per-frame path.
    failed: Option<String>,
    /// The serialized header line (no newline), rebuilt with `duration` at
    /// finish within its reserved width.
    header_line: String,
    version: CastVersion,
    probe: SizeProbe,
    /// Inbox `phux rec mark` and the `rec-mark` hotkey append to. `None`
    /// in tests that build a recorder over an in-memory sink.
    inbox: Option<phux_record::MarkInbox>,
    /// Output, resize, and marker events accepted since open.
    events_written: u64,
}

impl<W: Write + Seek> std::fmt::Debug for SessionRecorder<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionRecorder")
            .field("recording", &self.writer.is_some())
            .field("dims", &self.dims)
            .field("failed", &self.failed)
            .field("version", &self.version)
            .field("inbox", &self.inbox.is_some())
            .field("events_written", &self.events_written)
            .finish_non_exhaustive()
    }
}

impl SessionRecorder<BufWriter<File>> {
    /// Open `path` and write the header sized from the outer terminal (80x24
    /// when stdout is not a TTY). Runs before the TUI comes up, so a bad path
    /// is an ordinary CLI error.
    pub fn create(
        path: &Path,
        title: Option<&str>,
        version: CastVersion,
    ) -> Result<Self, AttachError> {
        let dims = tty_winsize().unwrap_or((80, 24));
        let mut recorder = Self::open(
            BufWriter::new(File::create(path)?),
            dims,
            title,
            version,
            true,
        )?;
        recorder.attach_inbox();
        Ok(recorder)
    }

    /// Open `path` at a fixed virtual cell grid that never consults the real
    /// terminal, so the cast gains no resize events (headless capture).
    pub fn create_virtual(
        path: &Path,
        cols: u16,
        rows: u16,
        title: Option<&str>,
        version: CastVersion,
    ) -> Result<Self, AttachError> {
        if cols == 0 || rows == 0 {
            return Err(AttachError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "virtual viewport must be non-zero",
            )));
        }
        let mut recorder = Self::open(
            BufWriter::new(File::create(path)?),
            (cols, rows),
            title,
            version,
            false,
        )?;
        let fixed = (cols, rows);
        recorder.probe = Box::new(move || Some(fixed));
        recorder.attach_inbox();
        Ok(recorder)
    }
}

impl<W: Write + Seek> SessionRecorder<W> {
    /// Write the header into `sink` and return a recorder ready for bytes.
    fn open(
        sink: W,
        dims: (u16, u16),
        title: Option<&str>,
        version: CastVersion,
        capture_env: bool,
    ) -> Result<Self, AttachError> {
        let header = CastHeader {
            cols: dims.0,
            rows: dims.1,
            timestamp: Some(super::client_state::unix_now()),
            // Idle clamping belongs to the export step, not the archive.
            idle_time_limit: None,
            command: None,
            title: title.map(ToOwned::to_owned),
            // A virtual capture is not running inside the recorded session,
            // so its own TERM would be a lie. The interactive tee records
            // the outer terminal's TERM and SHELL, which are the client's.
            env: if capture_env {
                recorded_env()
            } else {
                BTreeMap::new()
            },
            // The outer palette is unknowable here; the exporter themes.
            theme: None,
        };

        // Serialize once into a throwaway sink so `finish` knows the exact
        // byte length it may rewrite, without a second serializer.
        let probe_bytes = CastWriter::new(Vec::new(), &header, version)
            .and_then(CastWriter::finish)
            .map_err(record_err)?;
        let header_line = String::from_utf8_lossy(&probe_bytes)
            .trim_end_matches('\n')
            .to_owned();

        // v3 has no `duration` key at all, so there is nothing to rewrite and
        // no reason to pad.
        let slack = if version == CastVersion::V2 {
            HEADER_SLACK
        } else {
            0
        };
        let writer =
            CastWriter::new(SlackPad::new(sink, slack), &header, version).map_err(record_err)?;

        Ok(Self {
            writer: Some(writer),
            start: Instant::now(),
            dims,
            failed: None,
            header_line,
            version,
            probe: Box::new(tty_winsize),
            inbox: None,
            events_written: 0,
        })
    }

    /// Best-effort: a recording that cannot create its inbox still captures.
    fn attach_inbox(&mut self) {
        self.inbox = phux_record::MarkInbox::register().ok();
    }

    /// Test seam: build a recorder over an arbitrary sink with fixed initial
    /// dimensions, so no test depends on the size of the terminal it runs in.
    #[cfg(test)]
    fn with_writer(
        sink: W,
        cols: u16,
        rows: u16,
        title: Option<&str>,
        version: CastVersion,
    ) -> Result<Self, AttachError> {
        Self::open(sink, (cols, rows), title, version, true)
    }

    /// Test seam: watch `dir` for marker lines instead of the process inbox.
    #[cfg(test)]
    fn bind_inbox(&mut self, dir: &std::path::Path) {
        self.inbox = phux_record::MarkInbox::register_in(dir).ok();
    }

    /// Test seam: replace the winsize probe with a scripted one.
    #[cfg(test)]
    #[must_use]
    fn with_size_probe(mut self, probe: SizeProbe) -> Self {
        self.probe = probe;
        self
    }

    /// Record composited output bytes, timestamped now. Infallible: a failed
    /// write abandons the recording.
    pub fn record(&mut self, bytes: &[u8]) {
        self.record_at(Instant::now(), bytes);
    }

    /// [`Self::record`] for output that went by at `when`.
    pub fn record_at(&mut self, when: Instant, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let at = when.saturating_duration_since(self.start);
        let outcome = self.writer.as_mut().map(|w| w.output(at, bytes));
        match outcome {
            Some(Ok(())) => self.events_written = self.events_written.saturating_add(1),
            Some(Err(err)) => self.abandon(&err),
            None => {}
        }
    }

    /// Record an asciicast `m` marker at the current paint time.
    pub fn marker(&mut self, label: &str) {
        let at = self.start.elapsed();
        let outcome = self.writer.as_mut().map(|writer| writer.marker(at, label));
        match outcome {
            Some(Ok(())) => self.events_written = self.events_written.saturating_add(1),
            Some(Err(err)) => self.abandon(&err),
            None => {}
        }
    }

    /// Fold any labels posted to the inbox into `m` events.
    pub fn poll_marks(&mut self) {
        let polled = self.inbox.as_mut().map(phux_record::MarkInbox::poll);
        let Some(polled) = polled else {
            return;
        };
        let labels = match polled {
            Ok(labels) => labels,
            Err(err) => {
                tracing::warn!(error = %err, "recording marker inbox could not be read");
                self.inbox.take();
                return;
            }
        };
        for label in labels {
            self.marker(&label);
        }
    }

    /// Why the recording was abandoned, if it was.
    #[must_use]
    pub fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Events accepted since open, for the capture progress line.
    #[must_use]
    pub const fn events_written(&self) -> u64 {
        self.events_written
    }

    /// Emit a resize event only when the outer terminal's size changed
    /// (this runs every flush).
    pub fn poll_resize(&mut self) {
        let Some(dims) = (self.probe)() else {
            return;
        };
        if dims == self.dims {
            return;
        }
        self.dims = dims;
        let at = self.start.elapsed();
        let outcome = self.writer.as_mut().map(|w| w.resize(at, dims.0, dims.1));
        match outcome {
            Some(Ok(())) => self.events_written = self.events_written.saturating_add(1),
            Some(Err(err)) => self.abandon(&err),
            None => {}
        }
    }

    /// Flush the residual UTF-8 tail, backfill the header's `duration`, and
    /// close. Idempotent, so the pre-exit path and the CLI fallback can share
    /// it.
    pub fn finish_in_place(&mut self) -> Result<(), AttachError> {
        let Some(writer) = self.writer.take() else {
            // Abandoned: the prefix on disk is a playable asciicast without a
            // duration.
            return Ok(());
        };
        let elapsed_ms = writer.elapsed_ms();
        let padded = writer.finish().map_err(record_err)?;
        let mut sink = padded.into_inner();

        if let Some(line) = self.duration_header(elapsed_ms) {
            sink.seek(SeekFrom::Start(0))?;
            sink.write_all(&line)?;
        }
        sink.flush()?;
        Ok(())
    }

    /// Consuming convenience wrapper around [`Self::finish_in_place`].
    pub fn finish(mut self) -> Result<(), AttachError> {
        self.finish_in_place()
    }

    /// The replacement header line with `duration`, padded to the reserved
    /// width, or `None` when a rewrite would not be safe (v3, an unexpected
    /// shape, or no room).
    fn duration_header(&self, elapsed_ms: u64) -> Option<Vec<u8>> {
        if self.version != CastVersion::V2 {
            return None;
        }
        let body = self.header_line.strip_suffix('}')?;
        let line = format!(
            "{body},\"duration\":{}.{:03}}}",
            elapsed_ms / 1000,
            elapsed_ms % 1000
        );
        let width = self.header_line.len().checked_add(HEADER_SLACK)?;
        if line.len() > width {
            return None;
        }
        let mut bytes = line.into_bytes();
        bytes.resize(width, b' ');
        Some(bytes)
    }

    /// Give up on the recording after a write failure, warning exactly once.
    fn abandon(&mut self, err: &RecordError) {
        if self.failed.is_none() {
            self.failed = Some(err.to_string());
            // File-only sink: the alt screen is up and stderr is off limits.
            tracing::warn!(error = %err, "session recording stopped after a write failure");
        }
        self.writer = None;
    }
}

impl<W: Write + Seek> Drop for SessionRecorder<W> {
    fn drop(&mut self) {
        // The inbox file is this process's pid. Leaving it would make a
        // later `phux rec mark` append to a dead recording.
        drop(self.inbox.take());
    }
}

/// The `RenderSink` wrapper that feeds a [`SessionRecorder`] on the way past.
pub(crate) struct TeeSink<'a, W: Write, R: Write + Seek = BufWriter<File>> {
    pub(crate) inner: &'a mut W,
    pub(crate) rec: Rc<RefCell<SessionRecorder<R>>>,
}

impl<W: Write, R: Write + Seek> std::fmt::Debug for TeeSink<'_, W, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TeeSink").finish_non_exhaustive()
    }
}

impl<W: Write, R: Write + Seek> Write for TeeSink<'_, W, R> {
    /// Write through, then record only the bytes the inner sink accepted, so
    /// a short write never puts bytes in the recording the glass never got.
    /// `write_all`'s default loops on this, keeping one accounting point.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let taken = self.inner.write(buf)?;
        if let Some(accepted) = buf.get(..taken) {
            self.rec.borrow_mut().record(accepted);
        }
        Ok(taken)
    }

    /// Flush is the frame boundary, so it is also where the recorder checks
    /// for a resize — no SIGWINCH plumbing into the driver required.
    fn flush(&mut self) -> io::Result<()> {
        {
            let mut rec = self.rec.borrow_mut();
            rec.poll_resize();
            rec.poll_marks();
        }
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests;
