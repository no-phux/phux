//! Copy one host file onto another host's upload sandbox.
//!
//! The client reads `GET_FILE` chunks and writes each with `PUT_FILE`. One
//! chunk is held at a time. A dropped connection resumes from the last offset
//! the destination acknowledged, reusing the upload id, so the destination
//! publishes nothing until the source SHA-256 matches the digest it verifies.

use std::io::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use bytes::Bytes;
use phux_protocol::ids::{FileUploadId, ResourceId};
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, ErrorCode, FileChunk, MAX_FILE_UPLOAD_CHUNK,
    MAX_FILE_UPLOAD_SIZE, UPLOAD_CHUNK_RETRY_TEXT,
};
use sha2::{Digest, Sha256};
use tokio::time::{Instant, timeout_at};

use crate::attach::connection::Connection;
use crate::attach::{AttachError, Dial};

/// Bytes asked for per round trip: the wire's chunk ceiling.
#[allow(
    clippy::cast_possible_truncation,
    reason = "MAX_FILE_UPLOAD_CHUNK is 8 MiB, far below u32::MAX"
)]
const CHUNK: u32 = MAX_FILE_UPLOAD_CHUNK as u32;

/// First wait after a dropped connection or a busy upload chunk.
const RETRY_FLOOR: Duration = Duration::from_millis(20);
/// Cap on that wait. It doubles after each retry and resets after progress.
const RETRY_CAP: Duration = Duration::from_secs(1);
/// Stop repeating a busy chunk after this many tries or this long.
const BUSY_ATTEMPTS: u32 = 8;
const BUSY_LIMIT: Duration = Duration::from_secs(10);

/// What to copy, and which terminal selects the destination host.
#[derive(Debug, Clone)]
pub struct CopyRequest {
    /// Satellite to read, or `None` for the connected server.
    pub source_host: Option<String>,
    /// Absolute path on that host.
    pub source_path: String,
    /// Live terminal on the destination host. `PUT_FILE` uses it only to
    /// choose the host; the server chooses the sandbox path.
    pub terminal_id: ResourceId,
    /// Filename extension without a leading dot.
    pub extension: String,
}

/// A copy the destination published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyReceipt {
    /// Bytes the destination retained.
    pub bytes: u64,
    /// Whole-file SHA-256 the source reported and the destination verified.
    pub sha256: [u8; 32],
    /// Path the destination server published.
    pub path: String,
}

/// Why a copy did not publish a file.
#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    /// The connection failed before any byte was acknowledged.
    #[error(transparent)]
    Transport(AttachError),
    /// The server refused, or the digests disagreed. Nothing was published.
    #[error("{message}")]
    Refused {
        /// Wire code, when the server sent one.
        code: Option<ErrorCode>,
        /// Text for the operator.
        message: String,
    },
    /// The deadline elapsed. A partial upload, if any, stays unpublished.
    #[error("copy deadline elapsed")]
    Deadline,
}

/// Lowercase hex of a SHA-256 digest.
#[must_use]
pub fn sha256_hex(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    digest
        .iter()
        .flat_map(|byte| {
            [
                char::from(HEX[usize::from(byte >> 4)]),
                char::from(HEX[usize::from(byte & 15)]),
            ]
        })
        .collect()
}

/// Copy `request` through `dial`, reconnecting until `deadline`.
///
/// # Errors
///
/// [`CopyError::Transport`] when the first dial fails, [`CopyError::Deadline`]
/// when `deadline` passes, and [`CopyError::Refused`] when the server refuses
/// or the digests differ. A refusal publishes nothing.
pub async fn copy_on(
    dial: Dial,
    request: CopyRequest,
    deadline: Instant,
) -> Result<CopyReceipt, CopyError> {
    let mut transfer = Transfer::new(request);
    let mut conn = None;
    loop {
        if Instant::now() >= deadline {
            return Err(transfer.finish_deadline());
        }
        if conn.is_none() {
            match connect(&dial, &transfer).await {
                Ok(next) => conn = Some(next),
                Err(err) if transfer.acked == 0 => return Err(CopyError::Transport(err)),
                Err(_) => {
                    pause_until(deadline, transfer.bump_pause()).await;
                    continue;
                }
            }
        }
        let Some(current) = conn.as_mut() else {
            continue;
        };
        match exchange(current, &mut transfer, deadline).await {
            Exchange::Progress => transfer.note_progress(),
            Exchange::Backoff => pause_until(deadline, transfer.bump_pause()).await,
            Exchange::Reconnect => {
                transfer.note_reconnect();
                conn = None;
                pause_until(deadline, transfer.bump_pause()).await;
            }
            Exchange::Finished(result) => return result,
        }
    }
}

async fn pause_until(deadline: Instant, pause: Duration) {
    let wake = Instant::now().checked_add(pause).unwrap_or(deadline);
    tokio::time::sleep_until(wake.min(deadline)).await;
}

async fn connect(dial: &Dial, transfer: &Transfer) -> Result<Connection, AttachError> {
    let conn = Connection::connect_dial(dial).await?;
    transfer.hook.note_resume(transfer.acked);
    Ok(conn)
}

#[derive(Debug)]
enum Exchange {
    Progress,
    /// The same chunk should be sent again on this connection.
    Backoff,
    Reconnect,
    Finished(Result<CopyReceipt, CopyError>),
}

async fn exchange(conn: &mut Connection, transfer: &mut Transfer, deadline: Instant) -> Exchange {
    if transfer
        .pending
        .as_ref()
        .is_some_and(|pending| pending.offset == transfer.acked)
    {
        return put_held(conn, transfer, deadline).await;
    }
    transfer.pending = None;
    let command = Command::GetFile {
        host: transfer.source_host.clone(),
        path: transfer.source_path.clone(),
        offset: transfer.acked,
        max_bytes: CHUNK,
    };
    let reply = match round_trip(conn, transfer, deadline, command).await {
        Ok(reply) => reply,
        Err(end) => return end,
    };
    let chunk = match reply {
        CommandResult::OkWith(CommandValue::FileChunk(chunk)) => chunk,
        CommandResult::Error { code, message } => return transfer.on_command_error(code, &message),
        _ => {
            return Exchange::Finished(Err(refused(None, "unexpected reply to GET_FILE")));
        }
    };
    if let Err(message) = transfer.accept(&chunk) {
        return Exchange::Finished(Err(refused(None, &message)));
    }
    let source_sha = chunk.sha256;
    let data = Bytes::from(chunk.data);
    let mut hasher = transfer.hasher.clone();
    hasher.update(&data);
    if let Some(source) = source_sha {
        let local: [u8; 32] = hasher.clone().finalize().into();
        if local != source {
            return Exchange::Finished(Err(refused(
                None,
                "SHA-256 mismatch: the source digest differs from the bytes copied",
            )));
        }
    }
    transfer.pending = Some(PendingChunk {
        offset: transfer.acked,
        data: data.clone(),
        source_sha,
        hasher: hasher.clone(),
    });
    put_chunk(conn, transfer, deadline, data, source_sha, hasher).await
}

async fn put_held(conn: &mut Connection, transfer: &mut Transfer, deadline: Instant) -> Exchange {
    let Some(pending) = transfer.pending.clone() else {
        return Exchange::Finished(Err(refused(None, "the cached upload chunk is missing")));
    };
    transfer.hook.note_reuse();
    put_chunk(
        conn,
        transfer,
        deadline,
        pending.data,
        pending.source_sha,
        pending.hasher,
    )
    .await
}

async fn put_chunk(
    conn: &mut Connection,
    transfer: &mut Transfer,
    deadline: Instant,
    data: Bytes,
    source_sha: Option<[u8; 32]>,
    hasher: Sha256,
) -> Exchange {
    let command = Command::PutFile {
        upload_id: transfer.upload_id,
        terminal_id: transfer.terminal_id.clone(),
        extension: transfer.extension.clone(),
        offset: transfer.acked,
        data,
        final_chunk: source_sha.is_some(),
        sha256: source_sha,
    };
    let reply = match round_trip(conn, transfer, deadline, command).await {
        Ok(reply) => reply,
        Err(end) => return end,
    };
    match reply {
        CommandResult::OkWith(CommandValue::FileUpload(ack)) => {
            // The server already applied this chunk. Dropping before we record
            // the ack is a lost acknowledgement: the next attempt resends it.
            if transfer.hook.take_lost_ack() {
                return Exchange::Reconnect;
            }
            transfer.land_ack(ack.next_offset, ack.path, hasher, source_sha)
        }
        CommandResult::Error { code, message } => transfer.on_command_error(code, &message),
        _ => Exchange::Finished(Err(refused(None, "unexpected reply to PUT_FILE"))),
    }
}

async fn round_trip(
    conn: &mut Connection,
    transfer: &mut Transfer,
    deadline: Instant,
    command: Command,
) -> Result<CommandResult, Exchange> {
    let request_id = transfer.next_request();
    match timeout_at(deadline, conn.request(request_id, command)).await {
        Ok(Ok(reply)) => Ok(reply.into_result_ignoring_interleaved()),
        Ok(Err(_)) => Err(Exchange::Reconnect),
        Err(_) => Err(Exchange::Finished(Err(CopyError::Deadline))),
    }
}

fn refused(code: Option<ErrorCode>, message: &str) -> CopyError {
    CopyError::Refused {
        code,
        message: message.to_owned(),
    }
}

/// Whether `phux cp` should send the same chunk again.
///
/// Only the worker-budget text is retryable. Satellite-link saturation,
/// a full operation record, and bulk-command capacity are permanent for
/// this transfer.
pub(crate) fn retries_copy_refusal(code: ErrorCode, message: &str) -> bool {
    code == ErrorCode::ResourceExhausted && message.contains(UPLOAD_CHUNK_RETRY_TEXT)
}

/// `UNSUPPORTED_SATELLITE_ROUTE` is the wire name. Other codes keep the
/// server's message, which already says what was refused.
fn surface(code: ErrorCode, message: &str) -> String {
    if code == ErrorCode::UnsupportedSatelliteRoute {
        format!("UNSUPPORTED_SATELLITE_ROUTE: {message}")
    } else {
        message.to_owned()
    }
}

#[derive(Clone)]
struct PendingChunk {
    offset: u64,
    data: Bytes,
    source_sha: Option<[u8; 32]>,
    hasher: Sha256,
}

struct Transfer {
    source_host: Option<String>,
    source_path: String,
    terminal_id: ResourceId,
    extension: String,
    upload_id: FileUploadId,
    acked: u64,
    size: Option<u64>,
    hasher: Sha256,
    request_id: u32,
    pause: Duration,
    /// Set while the server asks us to send the same chunk again.
    busy_since: Option<Instant>,
    busy_tries: u32,
    /// The refusal we are retrying, reported if the busy cap or the deadline wins.
    last_refusal: Option<(ErrorCode, String)>,
    /// The `GET_FILE` chunk already in hand. `Bytes` is cloned for a busy
    /// retry, which shares this buffer instead of copying it.
    pending: Option<PendingChunk>,
    hook: TestHook,
}

impl Transfer {
    fn new(request: CopyRequest) -> Self {
        Self {
            source_host: request.source_host,
            source_path: request.source_path,
            terminal_id: request.terminal_id,
            extension: request.extension,
            upload_id: fresh_upload_id(),
            acked: 0,
            size: None,
            hasher: Sha256::new(),
            request_id: 1,
            pause: RETRY_FLOOR,
            busy_since: None,
            busy_tries: 0,
            last_refusal: None,
            pending: None,
            hook: TestHook::from_env(),
        }
    }

    fn note_progress(&mut self) {
        self.reset_pause();
        self.busy_since = None;
        self.busy_tries = 0;
        self.last_refusal = None;
        self.pending = None;
    }

    /// A dropped connection is a new attempt. The refusal from the old
    /// connection must not outlive it.
    fn note_reconnect(&mut self) {
        self.pending = None;
        self.last_refusal = None;
    }

    /// A deadline during a busy retry keeps the server's last refusal.
    fn finish_deadline(&mut self) -> CopyError {
        self.last_refusal
            .take()
            .map_or(CopyError::Deadline, |(code, message)| {
                refused(Some(code), &surface(code, &message))
            })
    }

    /// Retry only the worker-budget refusal. Quota and size use the same code
    /// and are permanent. A saturated satellite link, a full operation
    /// record, and a full bulk-command queue fail immediately: those
    /// refusals are not the chunk-busy text.
    fn on_command_error(&mut self, code: ErrorCode, message: &str) -> Exchange {
        let busy = retries_copy_refusal(code, message);
        if !busy {
            self.busy_since = None;
            self.busy_tries = 0;
            self.last_refusal = None;
            return Exchange::Finished(Err(refused(Some(code), &surface(code, message))));
        }
        self.last_refusal = Some((code, message.to_owned()));
        let started = *self.busy_since.get_or_insert_with(Instant::now);
        self.busy_tries = self.busy_tries.saturating_add(1);
        if self.busy_tries >= BUSY_ATTEMPTS
            || Instant::now().saturating_duration_since(started) >= BUSY_LIMIT
        {
            let message = format!(
                "upload server stayed busy after {BUSY_ATTEMPTS} tries: {}",
                surface(code, message)
            );
            return Exchange::Finished(Err(refused(Some(code), &message)));
        }
        self.hook.note_backoff();
        Exchange::Backoff
    }

    fn bump_pause(&mut self) -> Duration {
        let pause = self.pause;
        self.pause = self.pause.saturating_mul(2).min(RETRY_CAP);
        pause
    }

    const fn reset_pause(&mut self) {
        self.pause = RETRY_FLOOR;
    }

    const fn next_request(&mut self) -> u32 {
        let id = self.request_id;
        self.request_id = self.request_id.wrapping_add(1);
        id
    }

    fn accept(&mut self, chunk: &FileChunk) -> Result<(), String> {
        if chunk.size > MAX_FILE_UPLOAD_SIZE {
            return Err(format!(
                "file exceeds the {MAX_FILE_UPLOAD_SIZE} byte limit"
            ));
        }
        if self.size.is_some_and(|size| size != chunk.size) {
            return Err("the source changed during the copy; nothing was published".to_owned());
        }
        self.size = Some(chunk.size);
        let end = self
            .acked
            .saturating_add(u64::try_from(chunk.data.len()).unwrap_or(u64::MAX));
        if end > chunk.size || (chunk.sha256.is_some() && end != chunk.size) {
            return Err(format!(
                "the server returned {end} bytes for a {}-byte file",
                chunk.size
            ));
        }
        if chunk.sha256.is_none() && (chunk.data.is_empty() || end == chunk.size) {
            return Err("the server returned an empty or final chunk without a SHA-256".to_owned());
        }
        Ok(())
    }

    fn land_ack(
        &mut self,
        next_offset: u64,
        path: Option<String>,
        hasher: Sha256,
        source_sha: Option<[u8; 32]>,
    ) -> Exchange {
        let local: [u8; 32] = hasher.clone().finalize().into();
        if next_offset < self.acked {
            return Exchange::Finished(Err(refused(
                None,
                "the destination acknowledged an offset behind the copy",
            )));
        }
        if let Some(path) = path {
            return Exchange::Finished(Self::published(next_offset, path, local, source_sha));
        }
        if next_offset == self.acked {
            return Exchange::Finished(Err(refused(
                None,
                "the destination acknowledged no new bytes",
            )));
        }
        self.hasher = hasher;
        self.acked = next_offset;
        self.hook.on_ack(next_offset);
        if self.hook.take_drop() {
            Exchange::Reconnect
        } else {
            Exchange::Progress
        }
    }

    fn published(
        bytes: u64,
        path: String,
        local: [u8; 32],
        source_sha: Option<[u8; 32]>,
    ) -> Result<CopyReceipt, CopyError> {
        let Some(sha256) = source_sha else {
            return Err(refused(
                None,
                "the destination published a file before the final chunk",
            ));
        };
        if local != sha256 {
            return Err(refused(
                None,
                "SHA-256 mismatch: the source digest differs from the bytes copied",
            ));
        }
        Ok(CopyReceipt {
            bytes,
            sha256,
            path,
        })
    }
}

fn fresh_upload_id() -> FileUploadId {
    loop {
        if let Some(id) = FileUploadId::new(*uuid::Uuid::new_v4().as_bytes()) {
            return id;
        }
    }
}

/// Debug-build knobs. Unset, or in a release build, they do nothing: a copy
/// never drops itself and never writes a trace.
struct TestHook {
    fail_after_acks: Option<u64>,
    lose_ack: bool,
    lost: bool,
    acks: u64,
    dropped: bool,
    trace: Option<PathBuf>,
}

impl TestHook {
    fn from_env() -> Self {
        if !cfg!(debug_assertions) {
            return Self {
                fail_after_acks: None,
                lose_ack: false,
                lost: false,
                acks: 0,
                dropped: false,
                trace: None,
            };
        }
        Self {
            fail_after_acks: std::env::var("PHUX_TEST_CP_FAIL_AFTER_ACKS")
                .ok()
                .and_then(|value| value.parse().ok()),
            lose_ack: std::env::var_os("PHUX_TEST_CP_LOSE_ACK").is_some(),
            lost: false,
            acks: 0,
            dropped: false,
            trace: std::env::var_os("PHUX_TEST_CP_TRACE").map(PathBuf::from),
        }
    }

    /// `true` once, after a `PUT_FILE` acknowledgement the caller has not
    /// recorded yet, so the resend looks like that acknowledgement was lost.
    const fn take_lost_ack(&mut self) -> bool {
        if !self.lose_ack || self.lost {
            return false;
        }
        self.lost = true;
        self.dropped = true;
        true
    }

    fn on_ack(&mut self, offset: u64) {
        self.acks = self.acks.saturating_add(1);
        self.line(&format!("ack {offset}"));
    }

    /// `true` once, after the configured acknowledgement, so the caller
    /// drops the connection and resumes from that offset.
    fn take_drop(&mut self) -> bool {
        if self.dropped {
            return false;
        }
        if self.fail_after_acks == Some(self.acks) {
            self.dropped = true;
            return true;
        }
        false
    }

    fn note_backoff(&self) {
        self.line("backoff");
    }

    fn note_reuse(&self) {
        self.line("reuse");
    }

    fn note_resume(&self, offset: u64) {
        if self.dropped {
            self.line(&format!("resume {offset}"));
        }
    }

    fn line(&self, text: &str) {
        let Some(path) = &self.trace else {
            return;
        };
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{text}");
        }
    }
}

#[cfg(test)]
#[path = "copy_tests.rs"]
mod tests;
