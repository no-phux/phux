//! asciicast v2 / v3 reader and writer.
//!
//! NDJSON: a JSON object header, then one `[time, "code", "data"]` array per
//! event. v2 puts `width`/`height` on the header and writes absolute times;
//! v3 nests `term.cols`/`term.rows` (and `theme`) and writes intervals since
//! the previous event. A v2-only reader misreads v3 intervals as absolute
//! times, so v2 is the default written version.
//!
//! [`CastEvent::time_ms`] is absolute integer milliseconds in both directions,
//! formatted as `{secs}.{millis:03}` with integer arithmetic, so the `.cast`
//! and the GIF rendered from it cannot drift apart. Written times are clamped
//! monotonic. [`EventCode::Input`] exists only so foreign recordings
//! round-trip; phux never records input.

use std::collections::BTreeMap;
use std::io::Write;
use std::time::Duration;

use crate::error::RecordError;

mod reader;
pub use reader::read_cast;

/// Which asciicast revision to serialize.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CastVersion {
    /// Flat header dims, absolute event times. Read by every asciinema tool.
    #[default]
    V2,
    /// `term`-nested header dims, relative event intervals.
    V3,
}

impl CastVersion {
    /// The integer written into the header's `version` key.
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::V2 => 2,
            Self::V3 => 3,
        }
    }
}

/// The single-character event code of an asciicast event line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventCode {
    /// `o` — terminal output. The overwhelming majority of every recording.
    Output,
    /// `i` — terminal input. Read-only for phux; see the module docs.
    Input,
    /// `m` — a named marker.
    Marker,
    /// `r` — a resize; the data is `"{COLS}x{ROWS}"`.
    Resize,
    /// `x` — process exit; the data is the stringified exit status.
    Exit,
}

impl EventCode {
    /// The wire character for this code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Output => "o",
            Self::Input => "i",
            Self::Marker => "m",
            Self::Resize => "r",
            Self::Exit => "x",
        }
    }

    /// Parse a wire character, or `None` for an unknown code (which readers
    /// must tolerate: it is the format's only extension mechanism).
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "o" => Some(Self::Output),
            "i" => Some(Self::Input),
            "m" => Some(Self::Marker),
            "r" => Some(Self::Resize),
            "x" => Some(Self::Exit),
            _ => None,
        }
    }
}

/// The terminal color theme recorded in a cast header.
///
/// `palette` carries 8 or 16 entries; anything else is rejected on read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastTheme {
    /// Default foreground.
    pub fg: [u8; 3],
    /// Default background.
    pub bg: [u8; 3],
    /// 8 or 16 ANSI palette entries.
    pub palette: Vec<[u8; 3]>,
}

/// The asciicast header: everything known before the first event.
///
/// Optional fields are omitted when `None`, never written as `null`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CastHeader {
    /// Initial terminal width in columns.
    pub cols: u16,
    /// Initial terminal height in rows.
    pub rows: u16,
    /// Unix timestamp of the recording's start.
    pub timestamp: Option<u64>,
    /// The idle clamp that was applied, in seconds, for players to display.
    pub idle_time_limit: Option<f64>,
    /// The command that was recorded.
    pub command: Option<String>,
    /// A human title for the recording.
    pub title: Option<String>,
    /// Captured environment (conventionally just `TERM` and `SHELL`).
    pub env: BTreeMap<String, String>,
    /// The terminal theme in effect.
    pub theme: Option<CastTheme>,
}

/// One asciicast event, on the crate's absolute-millisecond timebase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastEvent {
    /// Milliseconds since session start, absolute in both v2 and v3.
    pub time_ms: u64,
    /// What kind of event this is.
    pub code: EventCode,
    /// The event payload, already unescaped.
    pub data: String,
}

/// A streaming asciicast writer.
///
/// The header goes out in [`CastWriter::new`] and the sink is flushed after
/// every event, so a crashed session leaves a playable prefix.
///
/// PTY reads can split a multi-byte character, so [`CastWriter::output`]
/// holds back an incomplete trailing UTF-8 sequence for the next call rather
/// than splicing U+FFFD at every chunk boundary.
pub struct CastWriter<W: Write> {
    sink: W,
    version: CastVersion,
    /// Absolute milliseconds of the last emitted event; the monotonic floor,
    /// and the base v3 intervals are measured from.
    last_ms: u64,
    /// Bytes held back because they are an incomplete UTF-8 sequence.
    tail: Vec<u8>,
}

impl<W: Write> std::fmt::Debug for CastWriter<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CastWriter")
            .field("version", &self.version)
            .field("last_ms", &self.last_ms)
            .field("pending_tail_bytes", &self.tail.len())
            .finish_non_exhaustive()
    }
}

impl<W: Write> CastWriter<W> {
    /// Open a writer, emitting the header line immediately.
    pub fn new(sink: W, header: &CastHeader, version: CastVersion) -> Result<Self, RecordError> {
        let mut this = Self {
            sink,
            version,
            last_ms: 0,
            tail: Vec::new(),
        };
        let line = serialize_header(header, version);
        this.sink.write_all(line.as_bytes())?;
        this.sink.write_all(b"\n")?;
        this.sink.flush()?;
        Ok(this)
    }

    /// Timestamp of the last emitted event, for callers that rewrite the
    /// header's `duration` key once the recording ends.
    #[must_use]
    pub const fn elapsed_ms(&self) -> u64 {
        self.last_ms
    }

    /// Record terminal output captured at `at` after session start.
    ///
    /// Emits at most one event: an incomplete trailing UTF-8 sequence is held
    /// back, and a chunk that decodes to nothing emits nothing at all.
    pub fn output(&mut self, at: Duration, bytes: &[u8]) -> Result<(), RecordError> {
        self.tail.extend_from_slice(bytes);
        let mut text = String::new();
        drain_utf8(&mut self.tail, &mut text);
        if text.is_empty() {
            return Ok(());
        }
        self.emit(duration_ms(at), EventCode::Output, &text)
    }

    /// Record a terminal resize to `cols` x `rows`.
    pub fn resize(&mut self, at: Duration, cols: u16, rows: u16) -> Result<(), RecordError> {
        self.emit(
            duration_ms(at),
            EventCode::Resize,
            &format!("{cols}x{rows}"),
        )
    }

    /// Record a named marker.
    pub fn marker(&mut self, at: Duration, label: &str) -> Result<(), RecordError> {
        self.emit(duration_ms(at), EventCode::Marker, label)
    }

    /// Record process exit with `status`.
    pub fn exit(&mut self, at: Duration, status: i32) -> Result<(), RecordError> {
        self.emit(duration_ms(at), EventCode::Exit, &status.to_string())
    }

    /// Flush any residual UTF-8 tail and return the sink.
    ///
    /// A tail still present here is genuinely truncated and is emitted as one
    /// U+FFFD rather than silently dropped.
    pub fn finish(mut self) -> Result<W, RecordError> {
        if !self.tail.is_empty() {
            self.tail.clear();
            let at = self.last_ms;
            self.emit(at, EventCode::Output, "\u{fffd}")?;
        }
        self.sink.flush()?;
        Ok(self.sink)
    }

    /// Serialize one event line and flush.
    fn emit(&mut self, at_ms: u64, code: EventCode, data: &str) -> Result<(), RecordError> {
        // A backwards clock must not produce a negative v3 interval.
        let ms = at_ms.max(self.last_ms);
        let stamp = match self.version {
            CastVersion::V2 => format_secs(ms),
            CastVersion::V3 => format_secs(ms - self.last_ms),
        };
        self.last_ms = ms;
        let line = format!("[{stamp}, \"{}\", {}]\n", code.as_str(), json_str(data));
        self.sink.write_all(line.as_bytes())?;
        self.sink.flush()?;
        Ok(())
    }
}

fn hex_of(color: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

/// Render whole milliseconds as fixed-3-decimal seconds without a float.
fn format_secs(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

/// Whole milliseconds of a `Duration`, saturating rather than wrapping.
fn duration_ms(at: Duration) -> u64 {
    u64::try_from(at.as_millis()).unwrap_or(u64::MAX)
}

/// JSON-escape a string via `serde_json` (recorded data is full of C0 bytes).
fn json_str(text: &str) -> String {
    serde_json::Value::String(text.to_owned()).to_string()
}

/// Move every decodable character out of `tail` and into `out`, leaving only
/// an incomplete trailing sequence behind.
///
/// Invalid bytes become one U+FFFD each; only a prefix of a valid sequence is
/// retained for the next chunk.
fn drain_utf8(tail: &mut Vec<u8>, out: &mut String) {
    loop {
        match std::str::from_utf8(tail) {
            Ok(text) => {
                out.push_str(text);
                tail.clear();
                return;
            }
            Err(err) => {
                let valid = err.valid_up_to();
                if let Some(head) = tail.get(..valid)
                    && let Ok(text) = std::str::from_utf8(head)
                {
                    out.push_str(text);
                }
                if let Some(bad) = err.error_len() {
                    out.push(char::REPLACEMENT_CHARACTER);
                    tail.drain(..valid.saturating_add(bad));
                } else {
                    tail.drain(..valid);
                    return;
                }
            }
        }
    }
}

/// Insertion-ordered JSON object builder: `serde_json::Map` would sort the
/// header keys, and the spec documents an order.
struct JsonObject {
    buf: String,
    empty: bool,
}

impl JsonObject {
    fn new() -> Self {
        Self {
            buf: String::from("{"),
            empty: true,
        }
    }

    /// Append `"key": <already-serialized value>`.
    fn raw(&mut self, key: &str, value: &str) {
        if !self.empty {
            self.buf.push(',');
        }
        self.empty = false;
        self.buf.push_str(&json_str(key));
        self.buf.push(':');
        self.buf.push_str(value);
    }

    fn string(&mut self, key: &str, value: &str) {
        self.raw(key, &json_str(value));
    }

    fn finish(mut self) -> String {
        self.buf.push('}');
        self.buf
    }
}

fn serialize_theme(theme: &CastTheme) -> String {
    let mut obj = JsonObject::new();
    obj.string("fg", &hex_of(theme.fg));
    obj.string("bg", &hex_of(theme.bg));
    // Colon-delimited, not an array, in both versions.
    let joined = theme
        .palette
        .iter()
        .map(|color| hex_of(*color))
        .collect::<Vec<_>>()
        .join(":");
    obj.string("palette", &joined);
    obj.finish()
}

fn serialize_env(env: &BTreeMap<String, String>) -> String {
    let mut obj = JsonObject::new();
    for (key, value) in env {
        obj.string(key, value);
    }
    obj.finish()
}

/// Append the shared optional tail (`timestamp`, `idle_time_limit`,
/// `command`, `title`, `env`) that both versions carry at top level.
fn push_common_optionals(obj: &mut JsonObject, header: &CastHeader) {
    if let Some(ts) = header.timestamp {
        obj.raw("timestamp", &ts.to_string());
    }
    if let Some(limit) = header.idle_time_limit
        && let Some(number) = serde_json::Number::from_f64(limit)
    {
        obj.raw("idle_time_limit", &number.to_string());
    }
    if let Some(command) = &header.command {
        obj.string("command", command);
    }
    if let Some(title) = &header.title {
        obj.string("title", title);
    }
    if !header.env.is_empty() {
        obj.raw("env", &serialize_env(&header.env));
    }
}

fn serialize_header(header: &CastHeader, version: CastVersion) -> String {
    let mut obj = JsonObject::new();
    obj.raw("version", &version.number().to_string());
    match version {
        CastVersion::V2 => {
            obj.raw("width", &header.cols.to_string());
            obj.raw("height", &header.rows.to_string());
            push_common_optionals(&mut obj, header);
            if let Some(theme) = &header.theme {
                obj.raw("theme", &serialize_theme(theme));
            }
        }
        CastVersion::V3 => {
            let mut term = JsonObject::new();
            term.raw("cols", &header.cols.to_string());
            term.raw("rows", &header.rows.to_string());
            if let Some(theme) = &header.theme {
                term.raw("theme", &serialize_theme(theme));
            }
            obj.raw("term", &term.finish());
            push_common_optionals(&mut obj, header);
        }
    }
    obj.finish()
}

/// Convert fractional seconds to whole milliseconds, saturating. NaN,
/// negatives, and overflow are handled before the cast.
pub(crate) fn secs_to_ms(secs: f64) -> u64 {
    if !secs.is_finite() || secs <= 0.0 {
        return 0;
    }
    let ms = (secs * 1000.0).round();
    // 2^63, exactly representable and below `u64::MAX`.
    if ms >= 9_223_372_036_854_775_808.0 {
        return u64::MAX;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the two guards above prove the value is finite, positive, and below 2^63"
    )]
    let whole = ms as u64;
    whole
}

#[cfg(test)]
mod tests;
