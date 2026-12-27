//! Sandboxed, acknowledged file uploads (`Command::PutFile`, ADR-0059).
//!
//! The client never chooses a path: an upload id maps to one partial file in
//! the server-owned upload directory, chunks are offset-checked, and the file
//! appears only after whole-file SHA-256 verification. An id is bound to the
//! principal that created it. The directory is held to [`UploadLimits`];
//! stale partials ([`PARTIAL_UPLOAD_TTL`]) are swept, completed files never.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use phux_protocol::ids::FileUploadId;
use phux_protocol::wire::frame::{
    CommandResult, CommandValue, ErrorCode, MAX_FILE_UPLOAD_SIZE, UPLOAD_CHUNK_RETRY_TEXT,
};
use sha2::Sha256;
use tokio::sync::{Semaphore, SemaphorePermit};

mod chunk;
mod quota;

use chunk::write_chunk;

/// The server is single-threaded, but per-client async tasks may interleave.
/// File operations contain no await, so one process-wide lock makes offset
/// checks + writes atomic without holding the registry lock across disk I/O.
static UPLOAD_LOCK: Mutex<()> = Mutex::new(());
const MAX_EXTENSION_LEN: usize = 16;
// Includes work waiting in spawn_blocking and work already running. Payload
// admission is independent of the protocol's per-frame maximum; a disconnected
// caller cannot release a running disk worker's reservation.
static UPLOAD_BUDGET: UploadBudget = UploadBudget::new(16, 32 * 1024 * 1024);

/// Default total bytes the upload directory may hold
/// (`PHUX_UPLOAD_MAX_BYTES`).
pub(in crate::runtime) const DEFAULT_UPLOAD_MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// Default number of uploads, finished or partial, the upload directory may
/// hold (`PHUX_UPLOAD_MAX_FILES`).
pub(in crate::runtime) const DEFAULT_UPLOAD_MAX_FILES: u64 = 10_000;
/// How long a partial upload may sit untouched before it is swept. A client
/// resumes within seconds of a reconnect; a day covers a phone left offline
/// overnight. One that was refused, for want of room too, is gone at once.
pub(in crate::runtime) const PARTIAL_UPLOAD_TTL: Duration = Duration::from_hours(24);

/// The upload directory's quota. `0` disables a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UploadLimits {
    /// Total bytes of finished and partial uploads.
    pub max_bytes: u64,
    /// Finished plus partial uploads.
    pub max_files: u64,
    /// Age past which an untouched partial upload is swept.
    pub partial_ttl: Duration,
}

impl UploadLimits {
    /// The limits `env` configures, else the defaults.
    pub(crate) fn from_env(env: &crate::runtime::ServerEnv) -> Self {
        Self {
            max_bytes: env.upload_max_bytes.unwrap_or(DEFAULT_UPLOAD_MAX_BYTES),
            max_files: env.upload_max_files.unwrap_or(DEFAULT_UPLOAD_MAX_FILES),
            partial_ttl: PARTIAL_UPLOAD_TTL,
        }
    }
}

struct UploadBudget {
    jobs: Semaphore,
    payload: Semaphore,
}

struct UploadReservation {
    _job: SemaphorePermit<'static>,
    _payload: SemaphorePermit<'static>,
}

impl UploadBudget {
    const fn new(jobs: usize, payload_bytes: usize) -> Self {
        Self {
            jobs: Semaphore::const_new(jobs),
            payload: Semaphore::const_new(payload_bytes),
        }
    }

    fn reserve(&'static self, chunk: &PutFileChunk) -> Result<UploadReservation, CommandResult> {
        let retained = chunk
            .data
            .capacity()
            .saturating_add(chunk.extension.capacity());
        let bytes = u32::try_from(retained).map_err(|_| upload_busy())?;
        let job = self.jobs.try_acquire().map_err(|_| upload_busy())?;
        let payload = self
            .payload
            .try_acquire_many(bytes)
            .map_err(|_| upload_busy())?;
        Ok(UploadReservation {
            _job: job,
            _payload: payload,
        })
    }
}

fn upload_busy() -> CommandResult {
    CommandResult::error(
        ErrorCode::ResourceExhausted,
        format!("file upload worker budget exhausted; {UPLOAD_CHUNK_RETRY_TEXT}"),
    )
}

pub(crate) struct PutFileChunk {
    pub upload_id: FileUploadId,
    pub extension: String,
    pub offset: u64,
    pub data: Vec<u8>,
    pub final_chunk: bool,
    pub sha256: Option<[u8; 32]>,
    /// [`upload_principal`] of the sender.
    pub principal: String,
}

pub(crate) async fn run_upload(
    root: PathBuf,
    limits: UploadLimits,
    chunk: PutFileChunk,
) -> CommandResult {
    // Before the worker reserves a slot or creates a part file, so a test
    // refusal leaves nothing in the upload directory.
    if debug_put_budget_exhausted() {
        return upload_busy();
    }
    let reservation = match UPLOAD_BUDGET.reserve(&chunk) {
        Ok(reservation) => reservation,
        Err(result) => return result,
    };
    match tokio::task::spawn_blocking(move || {
        let _reservation = reservation;
        hold_admitted_upload_for_tests();
        let _guard = UPLOAD_LOCK.lock().map_err(|_| {
            (
                ErrorCode::InternalError,
                "file upload lock poisoned".to_owned(),
            )
        })?;
        let result = write_chunk(&root, limits, &chunk);
        drop(chunk);
        result
    })
    .await
    {
        Ok(Ok(ack)) => CommandResult::OkWith(CommandValue::FileUpload(ack)),
        Ok(Err((code, message))) => CommandResult::error(code, message),
        Err(join_error) => CommandResult::error(
            ErrorCode::InternalError,
            format!("file upload worker failed: {join_error}"),
        ),
    }
}

/// Debug builds only. `PHUX_TEST_PUT_EXHAUST=always` refuses every `PUT_FILE`
/// before a part file exists; a positive count refuses that many chunks and
/// then admits them. Release builds ignore the variable.
fn debug_put_budget_exhausted() -> bool {
    use std::sync::atomic::{AtomicI64, Ordering};
    static LEFT: std::sync::OnceLock<AtomicI64> = std::sync::OnceLock::new();
    if !cfg!(debug_assertions) {
        return false;
    }
    let left = LEFT.get_or_init(|| {
        let remaining = match std::env::var("PHUX_TEST_PUT_EXHAUST").ok().as_deref() {
            Some("always") => i64::MAX,
            Some(text) => text.parse::<i64>().unwrap_or(0),
            None => 0,
        };
        AtomicI64::new(remaining)
    });
    loop {
        let current = left.load(Ordering::Relaxed);
        if current <= 0 {
            return false;
        }
        if left
            .compare_exchange(current, current - 1, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            return true;
        }
    }
}

/// Debug builds only. Testkit barrier (phux-sk2g): park an already-admitted
/// disk worker until `$PHUX_TEST_UPLOAD_HOLD/release` exists so a
/// public-connection test can prove accept/HELLO still run. Absent the env
/// var, this is a no-op. Release builds ignore the variable.
fn hold_admitted_upload_for_tests() {
    if !cfg!(debug_assertions) {
        return;
    }
    let Some(dir) = std::env::var_os("PHUX_TEST_UPLOAD_HOLD") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(dir.join("held"), []);
    let release = dir.join("release");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !release.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The upload directory, refused to a development build when it is the
/// production one (it is not profile-scoped).
pub(crate) fn upload_dir(env: &crate::runtime::ServerEnv) -> Result<PathBuf, String> {
    let dir = unguarded_upload_dir(env)?;
    phux_config::production::refuse_dev_on_production_state(&dir)?;
    Ok(dir)
}

/// `PHUX_UPLOAD_DIR` ([`crate::runtime::ServerEnv::upload_dir`]), else the data
/// directory's `phux/uploads`.
fn unguarded_upload_dir(env: &crate::runtime::ServerEnv) -> Result<PathBuf, String> {
    if let Some(path) = &env.upload_dir {
        return Ok(path.clone());
    }
    phux_config::data_root()
        .map(|root| root.join("uploads"))
        .ok_or_else(|| {
            "file upload directory unavailable: neither HOME nor XDG_DATA_HOME is set".to_owned()
        })
}

fn digest_reader(
    reader: &mut impl Read,
) -> Result<sha2::digest::Output<Sha256>, (ErrorCode, String)> {
    crate::about::file::sha256_of(reader).map_err(io_error)
}

fn path_string(path: &Path) -> Result<String, (ErrorCode, String)> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        (
            ErrorCode::InternalError,
            "file upload path is not valid UTF-8".to_owned(),
        )
    })
}

fn upload_too_large() -> (ErrorCode, String) {
    (
        ErrorCode::ResourceExhausted,
        format!("file upload exceeds the {MAX_FILE_UPLOAD_SIZE} byte limit"),
    )
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "the owned signature is required for direct use with Result::map_err"
)]
fn io_error(err: std::io::Error) -> (ErrorCode, String) {
    (
        ErrorCode::InternalError,
        format!("file upload I/O failed: {err}"),
    )
}

#[cfg(test)]
mod tests;
