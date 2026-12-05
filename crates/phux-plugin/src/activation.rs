//! Local activation evidence, not configuration intent or a remote health RPC.
//!
//! Readers must supply evidence from a currently connected local HELLO. A saved
//! PID, socket filename, manifest validation, or old report is never sufficient.
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::catalog::CatalogSnapshot;

/// Maximum serialized report, including the exact normalized source snapshot.
pub const MAX_REPORT_BYTES: usize = 1_048_576;
/// Maximum admitted runtime observations in one report.
pub const MAX_ENTRIES: usize = 1024;
/// Heartbeats older than this are unknown, even if the process is still alive.
pub const MAX_AGE: Duration = Duration::from_secs(20);
/// Profile-local report name. Socket and incarnation fences prevent cross-use.
pub const REPORT_FILE: &str = "plugin-activation.json";

/// Observed state of one server-owned contribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivationStatus {
    /// A supervised child has started and has not been observed exiting.
    Running,
    /// A hook is installed in the live dispatcher (not proof it has executed).
    Active,
    /// Deliberately exited zero, disabled, paused, or server stopped.
    Stopped,
    /// Failed and awaiting the next bounded retry.
    Backoff,
    /// Retry policy exhausted.
    GaveUp,
    /// Global sidecar cap prevented admission.
    CapSkipped,
    /// Preparation or activation failed.
    Error,
    /// Owner cannot apply this change live.
    RestartRequired,
}

/// A startup or event observation scoped to the report's generation/incarnation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryObservation {
    /// Manifest identity.
    pub plugin_id: String,
    /// Manifest-local entry identity.
    pub entry_id: String,
    /// `startup` or `event`.
    pub kind: String,
    /// Exact code root retained by this activation.
    pub plugin_root: PathBuf,
    /// Runtime observation, never inferred from manifest validity.
    pub status: ActivationStatus,
    /// Direct child identity, only while running.
    pub pid: Option<i32>,
    /// Milliseconds before retry when in backoff.
    pub retry_after_ms: Option<u64>,
    /// Bounded last transition/failure diagnostic.
    pub reason: String,
}

/// Doorbell admission is deliberately distinct from reconciled activation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadStatus {
    /// Request reached the owner; preparation/retirement not finished.
    Pending,
    /// Latest requested generation installed in the existing runtime owners.
    Reconciled,
    /// Latest request rejected; preceding working generation retained.
    Rejected,
    /// Server paused or shut down.
    Stopped,
}

/// Rejected attempt. The working source/generation is retained separately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectedGeneration {
    /// Monotonic requested attempt in this incarnation.
    pub requested: u64,
    /// Precise bounded preparation failure.
    pub reason: String,
}

/// One atomic report from the supervisor and existing event-hook owner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivationReport {
    /// Format version; unknown formats are not interpreted.
    pub schema_version: u16,
    /// `HELLO_OK.server_id` bytes supplied by `ServerState`, not invented here.
    pub server_incarnation: Vec<u8>,
    /// Server PID, additionally compared with live local peer credentials.
    pub server_pid: i32,
    /// Exact local socket used by the supervisor.
    pub socket: PathBuf,
    /// Socket filesystem identity prevents a replaced path from matching.
    pub socket_device: u64,
    /// Socket filesystem identity.
    pub socket_inode: u64,
    /// Last publication time, refreshed by the supervisor heartbeat.
    pub observed_unix_ms: u64,
    /// Monotonic accepted activation generation within this incarnation.
    pub generation: u64,
    /// Latest queued reload attempt.
    pub requested: u64,
    /// Latest fully reconciled attempt.
    pub reconciled: u64,
    /// Queue/reconcile result, not a successful doorbell write.
    pub reload: ReloadStatus,
    /// Rejection preserves the working generation and exact source.
    pub rejected: Option<RejectedGeneration>,
    /// Exact normalized source. Comparing this avoids a second file hash race.
    pub source: CatalogSnapshot,
    /// Runtime-owned entries, including cap skips and deliberate stops.
    pub entries: Vec<EntryObservation>,
}

/// Evidence from a successfully negotiated *local* connection held by the reader.
#[derive(Debug)]
pub struct LiveObserver<'a> {
    /// Connected socket path.
    pub socket: &'a Path,
    /// `HELLO_OK.server_id` from that connection.
    pub server_incarnation: &'a [u8],
    /// PID from that connection's Unix peer credentials, never a pidfile.
    pub peer_pid: Option<i32>,
    /// Current configured snapshot, loaded through the shared catalog.
    pub source: &'a CatalogSnapshot,
}

/// A retained report is diagnostic data only when current evidence is missing.
#[derive(Debug, Clone, PartialEq)]
pub enum Observation {
    /// Source, incarnation, local peer and heartbeat all matched.
    Current(Box<ActivationReport>),
    /// Never present an unknown observation as active.
    Unknown {
        /// Precise reason current activation cannot be established.
        reason: String,
        /// Only supplied after identity fences match; may explain a rejection.
        last: Option<Box<ActivationReport>>,
    },
}

/// Milliseconds since the Unix epoch, saturating on unusual system clocks.
#[must_use]
pub fn unix_ms() -> u64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

/// Compare normalized sources independently of adapter-assigned generation.
#[must_use]
pub fn same_source(a: &CatalogSnapshot, b: &CatalogSnapshot) -> bool {
    a.rows == b.rows && a.entries == b.entries && a.manifests == b.manifests
}

/// Publish one private, bounded, atomic report. No package files are modified.
/// # Errors
/// Refuses oversized reports, filesystem failures, and development writes to
/// production state. Failure must not be interpreted as healthy activation.
pub fn write_report(state_dir: &Path, report: &ActivationReport) -> io::Result<()> {
    crate::paths::create_state_dir(state_dir)?;
    validate_bounds(report)?;
    let bytes = serde_json::to_vec(report).map_err(io::Error::other)?;
    if bytes.len() > MAX_REPORT_BYTES {
        return Err(io::Error::other("activation report exceeds 1 MiB"));
    }
    let pending = state_dir.join(format!(
        ".{REPORT_FILE}.{}.{}.tmp",
        report.server_pid, report.observed_unix_ms
    ));
    publish(&pending, &state_dir.join(REPORT_FILE), &bytes)
}

fn publish(pending: &Path, destination: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(pending)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| std::fs::rename(pending, destination));
    if result.is_err() {
        // Only remove a file this publication actually created. A failed
        // create_new is never authority to unlink another writer's temp file.
        let _ = std::fs::remove_file(pending);
    }
    result
}

fn validate_bounds(report: &ActivationReport) -> io::Result<()> {
    if report.schema_version != 1 || report.entries.len() > MAX_ENTRIES {
        return Err(io::Error::other(
            "invalid activation report version or entry count",
        ));
    }
    if report.entries.iter().any(|entry| entry.reason.len() > 2048)
        || report
            .rejected
            .as_ref()
            .is_some_and(|rejected| rejected.reason.len() > 2048)
    {
        return Err(io::Error::other("activation diagnostic exceeds 2048 bytes"));
    }
    Ok(())
}

/// Read current local evidence. Unreachable/remote clients must pass `None`;
/// this deliberately refuses to elevate an old local report to live health.
#[must_use]
pub fn read_observation(state_dir: &Path, live: Option<&LiveObserver<'_>>) -> Observation {
    let Some(live) = live else {
        return unknown("local server observer unreachable or unavailable");
    };
    let report = match read_report(state_dir) {
        Ok(report) => report,
        Err(error) => return unknown(&format!("activation observation unavailable: {error}")),
    };
    if let Err(reason) = validate_identity(&report, live) {
        return unknown(&reason);
    }
    if !same_source(&report.source, live.source) {
        return Observation::Unknown {
            reason: "configured source differs from the reconciled activation generation".into(),
            last: Some(Box::new(report)),
        };
    }
    Observation::Current(Box::new(report))
}

fn unknown(reason: &str) -> Observation {
    Observation::Unknown {
        reason: reason.into(),
        last: None,
    }
}

fn read_report(state_dir: &Path) -> io::Result<ActivationReport> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // A corrupt/symlinked FIFO must not hang doctor while opening evidence.
        options.custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW);
    }
    let file = options.open(state_dir.join(REPORT_FILE))?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("activation report is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take((MAX_REPORT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_REPORT_BYTES {
        return Err(io::Error::other("activation report exceeds 1 MiB"));
    }
    let report = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    validate_bounds(&report)?;
    Ok(report)
}

fn validate_identity(report: &ActivationReport, live: &LiveObserver<'_>) -> Result<(), String> {
    if report.server_incarnation.is_empty()
        || report.server_incarnation != live.server_incarnation
        || live.peer_pid != Some(report.server_pid)
        || report.server_pid <= 0
    {
        return Err(
            "activation report does not match the connected local server incarnation".into(),
        );
    }
    if report.socket != live.socket {
        return Err("activation report belongs to another socket".into());
    }
    let (device, inode) = socket_identity(live.socket).map_err(|error| error.to_string())?;
    if (report.socket_device, report.socket_inode) != (device, inode) {
        return Err("activation observation socket was replaced".into());
    }
    let now = unix_ms();
    if report.observed_unix_ms > now.saturating_add(1000)
        || u128::from(now.saturating_sub(report.observed_unix_ms)) > MAX_AGE.as_millis()
    {
        return Err("activation observation heartbeat expired or clock changed".into());
    }
    Ok(())
}

/// Filesystem identity of a local Unix socket, never a process-existence probe.
/// # Errors
/// Refuses missing/non-socket paths and platforms without local socket evidence.
pub fn socket_identity(socket: &Path) -> io::Result<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
        let metadata = std::fs::metadata(socket)?;
        if !metadata.file_type().is_socket() {
            return Err(io::Error::other("observation target is not a Unix socket"));
        }
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = socket;
        Err(io::Error::other("local socket observation unsupported"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn report(socket: &Path, source: CatalogSnapshot) -> ActivationReport {
        let (socket_device, socket_inode) = socket_identity(socket).unwrap();
        ActivationReport {
            schema_version: 1,
            server_incarnation: vec![7; 16],
            server_pid: i32::try_from(std::process::id()).unwrap(),
            socket: socket.to_path_buf(),
            socket_device,
            socket_inode,
            observed_unix_ms: unix_ms(),
            generation: 1,
            requested: 0,
            reconciled: 0,
            reload: ReloadStatus::Reconciled,
            rejected: None,
            source,
            entries: Vec::new(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn identity_heartbeat_source_and_socket_replacement_fail_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let socket = tmp.path().join("private.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let source = CatalogSnapshot::from_entries(tmp.path(), &[], 0);
        let mut report = report(&socket, source.clone());
        let live = LiveObserver {
            socket: &socket,
            server_incarnation: &[7; 16],
            peer_pid: Some(report.server_pid),
            source: &source,
        };
        write_report(tmp.path(), &report).unwrap();
        assert!(matches!(
            read_observation(tmp.path(), Some(&live)),
            Observation::Current(_)
        ));
        // A currently running PID is not an incarnation fence.
        let wrong = LiveObserver {
            server_incarnation: &[8; 16],
            ..live
        };
        assert!(matches!(
            read_observation(tmp.path(), Some(&wrong)),
            Observation::Unknown { last: None, .. }
        ));
        let no_pid = LiveObserver {
            peer_pid: None,
            ..live
        };
        assert!(matches!(
            read_observation(tmp.path(), Some(&no_pid)),
            Observation::Unknown { .. }
        ));
        report.observed_unix_ms = 0;
        write_report(tmp.path(), &report).unwrap();
        assert!(matches!(
            read_observation(tmp.path(), Some(&live)),
            Observation::Unknown { .. }
        ));
        report.observed_unix_ms = unix_ms();
        write_report(tmp.path(), &report).unwrap();
        let other_source = CatalogSnapshot::from_entries(
            tmp.path(),
            &[phux_config::plugin::PluginConfigEntry {
                manifest: tmp.path().join("missing.toml"),
                enabled: true,
            }],
            0,
        );
        let changed = LiveObserver {
            source: &other_source,
            ..live
        };
        assert!(matches!(
            read_observation(tmp.path(), Some(&changed)),
            Observation::Unknown { last: Some(_), .. }
        ));
        std::fs::remove_file(&socket).unwrap();
        let _replacement = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert!(matches!(
            read_observation(tmp.path(), Some(&live)),
            Observation::Unknown { last: None, .. }
        ));
    }

    #[cfg(unix)]
    #[test]
    fn oversized_and_future_reports_are_unknown_and_publication_is_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let socket = tmp.path().join("private.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let source = CatalogSnapshot::from_entries(tmp.path(), &[], 0);
        let mut report = report(&socket, source.clone());
        let live = LiveObserver {
            socket: &socket,
            server_incarnation: &[7; 16],
            peer_pid: Some(report.server_pid),
            source: &source,
        };
        write_report(tmp.path(), &report).unwrap();
        assert_eq!(
            std::fs::metadata(tmp.path().join(REPORT_FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        let pending = tmp.path().join(format!(
            ".{REPORT_FILE}.{}.{}.tmp",
            report.server_pid, report.observed_unix_ms
        ));
        std::fs::write(&pending, b"another writer").unwrap();
        assert!(write_report(tmp.path(), &report).is_err());
        assert_eq!(
            std::fs::read(&pending).unwrap(),
            b"another writer",
            "failed publication must not remove an unowned temp file"
        );
        report.schema_version = 99;
        assert!(write_report(tmp.path(), &report).is_err());
        std::fs::write(
            tmp.path().join(REPORT_FILE),
            serde_json::to_vec(&report).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            read_observation(tmp.path(), Some(&live)),
            Observation::Unknown { .. }
        ));
        std::fs::write(
            tmp.path().join(REPORT_FILE),
            vec![b' '; MAX_REPORT_BYTES + 1],
        )
        .unwrap();
        assert!(matches!(
            read_observation(tmp.path(), Some(&live)),
            Observation::Unknown { .. }
        ));
        std::fs::remove_file(tmp.path().join(REPORT_FILE)).unwrap();
        std::os::unix::fs::symlink(&socket, tmp.path().join(REPORT_FILE)).unwrap();
        assert!(matches!(
            read_observation(tmp.path(), Some(&live)),
            Observation::Unknown { .. }
        ));
    }

    #[test]
    fn missing_observer_and_missing_report_are_unknown() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(matches!(
            read_observation(tmp.path(), None),
            Observation::Unknown { .. }
        ));
    }
}
