//! The process-wide sink the server records through.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use phux_config::AuditReads;
use serde_json::Value;

use super::{AuditActor, AuditLog, Entry, Kind, Outcome, Transport};

/// Audit records that could not be written (`docs/security.md#audit-log`); `phux doctor`
/// warns while it is non-zero.
static AUDIT_WRITE_FAILURES: phux_perf::Counter = phux_perf::Counter::new();

static LOG: Mutex<Option<AuditLog>> = Mutex::new(None);
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Gets every record in the place of a log here.
type Told = Box<dyn Fn(Entry) + Send>;

static TOLD: Mutex<Option<Told>> = Mutex::new(None);

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// A test's own log, so parallel tests never share the global sink.
    static TEST_LOG: std::cell::RefCell<Option<AuditLog>> = const { std::cell::RefCell::new(None) };
}

/// The directory's name.
const DIR: &str = "audit";

/// Where this profile's audit log lives.
#[must_use]
pub fn default_dir() -> PathBuf {
    crate::telemetry::state_dir().join(DIR)
}

/// Where the server at `socket` keeps its log: one of 2.0 with its store, one of
/// 1.x in this profile's state.
#[must_use]
pub fn dir_of(socket: &Path) -> PathBuf {
    with_store(socket).unwrap_or_else(default_dir)
}

fn with_store(socket: &Path) -> Option<PathBuf> {
    let two = Some(socket).filter(|socket| !phux_config::socket::is_line_one(socket))?;
    let store = crate::place::dir_of(two).ok()?;
    Some(store.join(DIR))
}

/// Start recording for this process (the server, once at startup) using the
/// default [`AuditReads::Summary`] local-read folding mode. A failure is
/// logged and counted; the server runs without an audit log.
pub fn init(dir: &Path) {
    init_with_reads(dir, AuditReads::Summary);
}

/// Start recording for this process with `reads` controlling whether local
/// owner reads fold into `command.summary` records.
pub(crate) fn init_with_reads(dir: &Path, reads: AuditReads) {
    match AuditLog::open_with_reads(dir, reads) {
        Ok(log) => {
            *LOG.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(log);
            ENABLED.store(true, Ordering::Relaxed);
        }
        Err(error) => failed(&error),
    }
}

/// The server's recording: [`init`] on start, [`shutdown`] on drop. Start
/// it before any listener loads the workload registry, so the registry's
/// first snapshot is the credential baseline.
#[derive(Debug)]
pub struct Recording(());

impl Recording {
    /// Start recording to [`default_dir`] with the default local-read mode.
    #[must_use]
    pub fn start() -> Self {
        Self::start_with_reads(AuditReads::Summary)
    }

    /// Start recording to [`default_dir`] with `reads` controlling whether
    /// local owner reads fold into `command.summary` records.
    #[must_use]
    pub(crate) fn start_with_reads(reads: AuditReads) -> Self {
        init_with_reads(&default_dir(), reads);
        Self(())
    }

    /// Start recording in `store`, a server's own directory.
    #[must_use]
    pub fn start_in(store: &Path, reads: AuditReads) -> Self {
        init_with_reads(&store.join(DIR), reads);
        Self(())
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        shutdown();
    }
}

/// Tell `to` every record from now on: the log and its key are another
/// process's.
pub fn tell(to: impl Fn(Entry) + Send + 'static) {
    *TOLD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(to));
    ENABLED.store(true, Ordering::Relaxed);
}

/// Flush pending read summaries, sync, and close the log (server shutdown).
pub fn shutdown() {
    ENABLED.store(false, Ordering::Relaxed);
    let mut log = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(log) = log.as_mut() {
        settle(log);
    }
}

/// Write what is still only counted, and go on: this process is about to
/// become another program.
pub fn write_out() {
    let mut log = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(log) = log.as_mut() {
        settle(log);
    }
}

fn settle(log: &mut AuditLog) {
    for written in [log.flush_summaries(), log.sync()] {
        if let Err(error) = written {
            failed(&error);
        }
    }
}

/// Flush any folded local-read summaries whose minute window has closed.
pub(crate) fn flush_due() {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let mut log = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(Err(error)) = log
        .as_mut()
        .map(|log| log.flush_due_at(jiff::Timestamp::now()))
    {
        drop(log);
        failed(&error);
    }
}

/// Periodically flush folded local-read summaries at each minute boundary
/// while the server runs; spawn once on the server runtime.
pub async fn run_summary_flush_task() {
    loop {
        let now = jiff::Timestamp::now();
        let wait_secs = u64::try_from(60 - now.as_second().rem_euclid(60)).unwrap_or(60);
        tokio::time::sleep(std::time::Duration::from_secs(wait_secs.max(1))).await;
        let _ = tokio::task::spawn_blocking(flush_due).await;
    }
}

/// Whether records are being written; callers skip building one otherwise.
#[must_use]
pub fn enabled() -> bool {
    #[cfg(any(test, feature = "testing"))]
    if TEST_LOG.with(|log| log.borrow().is_some()) {
        return true;
    }
    ENABLED.load(Ordering::Relaxed)
}

/// Append `entry`, or count why not. Never fails the caller.
pub fn record(entry: Entry) {
    record_with_client(entry, None, true);
}

/// Include the client label in summaries. Mutating reads must pass `foldable = false`.
pub fn record_with_client(entry: Entry, client: Option<String>, foldable: bool) {
    #[cfg(any(test, feature = "testing"))]
    let Some((entry, client)) = TEST_LOG.with(|slot| match slot.borrow_mut().as_mut() {
        Some(log) => {
            if let Err(error) = log.append_with_client(entry, client, foldable) {
                failed(&error);
            }
            None
        }
        None => Some((entry, client)),
    }) else {
        return;
    };
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let told = TOLD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(told) = &*told {
        return told(entry);
    }
    drop(told);
    let mut log = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(Err(error)) = log
        .as_mut()
        .map(|log| log.append_with_client(entry, client, foldable))
    {
        drop(log);
        failed(&error);
    }
}

/// Record a refused remote admission from `source`.
pub fn refused(transport: Transport, source: std::net::IpAddr, reason: &str) {
    emit(
        Kind::ConnectionRefused,
        AuditActor::anonymous(transport),
        "open",
        None,
        Outcome::Denied,
        serde_json::json!({ "source": source.to_string(), "reason": reason }),
    );
}

/// Active credentials per registry path, as last audited.
static REGISTRIES: Mutex<
    std::collections::BTreeMap<PathBuf, std::collections::BTreeMap<String, AuditedGrants>>,
> = Mutex::new(std::collections::BTreeMap::new());

/// Audit how a valid registry snapshot differs from the last one seen at
/// `path`. The first snapshot per path is the baseline; several listeners
/// tracking one file report each change once.
pub fn registry_loaded(path: &Path, registry: &crate::workload::WorkloadRegistry) {
    if !enabled() {
        return;
    }
    let now: std::collections::BTreeMap<String, AuditedGrants> = registry
        .credentials()
        .iter()
        .filter(|credential| credential.revoked_at.is_none())
        .map(|credential| {
            (
                credential.id.clone(),
                AuditedGrants {
                    scopes: credential.scopes().to_vec(),
                    share: credential
                        .share_scopes()
                        .iter()
                        .map(ToString::to_string)
                        .collect(),
                },
            )
        })
        .collect();
    let before = REGISTRIES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(path.to_owned(), now.clone());
    let Some(before) = before else { return };
    let changes = now
        .iter()
        .filter(|(id, _)| !before.contains_key(*id))
        .map(|(id, scopes)| (Kind::CredentialAdded, id, scopes))
        .chain(
            before
                .iter()
                .filter(|(id, _)| !now.contains_key(*id))
                .map(|(id, scopes)| (Kind::CredentialRemoved, id, scopes)),
        );
    for (kind, id, grants) in changes {
        let mut detail = serde_json::json!({ "scopes": grants.scopes });
        if !grants.share.is_empty() {
            detail["share"] = serde_json::json!(grants.share);
        }
        emit(
            kind,
            AuditActor::server(),
            if kind == Kind::CredentialAdded {
                "add"
            } else {
                "remove"
            },
            Some(id.clone()),
            Outcome::Allowed,
            detail,
        );
    }
}

/// Terminal scopes and share grants last seen for one credential. The diff
/// is by id; both are recorded so a share mint or revoke names its folder.
#[derive(Clone, PartialEq, Eq)]
struct AuditedGrants {
    scopes: Vec<String>,
    share: Vec<String>,
}

/// Shorthand for [`record`].
pub fn emit(
    kind: Kind,
    actor: AuditActor,
    action: impl Into<String>,
    target: Option<String>,
    outcome: Outcome,
    detail: Value,
) {
    if enabled() {
        record(Entry {
            kind,
            actor,
            action: action.into(),
            target,
            outcome,
            detail,
        });
    }
}

/// Records this process could not write.
pub fn write_failures() -> u64 {
    AUDIT_WRITE_FAILURES.get()
}

fn failed(error: &io::Error) {
    AUDIT_WRITE_FAILURES.incr();
    let count = AUDIT_WRITE_FAILURES.get();
    // The first failure, then every power of two: a full disk must not
    // flood the server log in turn.
    if count.is_power_of_two() {
        tracing::warn!(%error, failures = count, "audit record not written");
    }
}

/// Flush pending summaries and stop routing this thread's records (tests only).
#[cfg(any(test, feature = "testing"))]
pub fn release_test_capture() {
    TEST_LOG.with(|slot| {
        if let Some(mut log) = slot.borrow_mut().take() {
            let _ = log.flush_summaries();
        }
    });
}

/// Route this thread's records to `log` (tests only).
#[cfg(any(test, feature = "testing"))]
pub(crate) fn capture(mut log: AuditLog, rotate_at: u64) {
    log.rotate_at = rotate_at;
    TEST_LOG.with(|slot| *slot.borrow_mut() = Some(log));
}
