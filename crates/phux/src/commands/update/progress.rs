//! What `phux update` is doing while it works.
//!
//! An update fetches a manifest, downloads a multi-megabyte archive, checks
//! its signature, replaces binaries and hands the server off. Without a word
//! between those steps a slow link looks like a hang. Each step is reported
//! as a [`Phase`]; a person at a terminal sees one stderr line rewritten in
//! place, with the download's size as it grows. Pipes and `--json` see
//! nothing, so their output is exactly what it was.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_client_runtime::release::Channel;

/// How often the download line repaints its byte count.
const PERIOD: Duration = Duration::from_millis(250);

/// One step of an update, reported as it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Reading the channel's release manifest.
    Checking(Channel),
    /// The manifest and its signature do not fit yet; reading them again.
    Publishing(Channel),
    /// Downloading `version`'s archive into `dest`.
    Downloading { version: String, dest: PathBuf },
    /// Checking the archive against its signed checksum.
    Verifying,
    /// Replacing the installed binaries.
    Installing,
    /// Asking the running server to re-exec into the new binary.
    HandingOff,
}

impl Phase {
    /// The line a person reads for this phase.
    pub(crate) fn line(&self) -> String {
        match self {
            Self::Checking(channel) => format!("checking the {} channel...", channel.as_str()),
            Self::Publishing(channel) => format!(
                "the {} channel is being published just now; waiting...",
                channel.as_str()
            ),
            Self::Downloading { version, .. } => format!("downloading phux {version}..."),
            Self::Verifying => "verifying the signature...".to_owned(),
            Self::Installing => "installing...".to_owned(),
            Self::HandingOff => "handing the server off...".to_owned(),
        }
    }
}

/// Report nothing: tests that do not watch progress.
#[cfg(test)]
pub(crate) fn silent(_: Phase) {}

/// The stderr line a person at a terminal watches. Each phase rewrites it,
/// and a download repaints its size until the next phase begins.
#[derive(Default)]
pub(crate) struct TerminalProgress {
    watcher: Mutex<Option<Watcher>>,
}

struct Watcher {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl TerminalProgress {
    /// Whether this run should show progress: a person, not a pipe or JSON.
    pub(crate) fn wanted(json: bool) -> bool {
        !json && std::io::IsTerminal::is_terminal(&std::io::stderr())
    }

    /// Show `phase`, replacing whatever the line said before.
    pub(crate) fn report(&self, phase: Phase) {
        self.stop_watcher();
        let line = phase.line();
        paint(&line);
        if let Phase::Downloading { dest, .. } = phase {
            self.watch(line, dest);
        }
    }

    /// End the line so the outcome starts on its own.
    pub(crate) fn finish(&self) {
        self.stop_watcher();
        eprint!("\r\x1b[K");
        let _ = std::io::stderr().flush();
    }

    fn watch(&self, line: String, dest: PathBuf) {
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            while !seen.load(Ordering::Relaxed) {
                std::thread::sleep(PERIOD);
                if let Some(size) = downloaded(&dest) {
                    paint(&format!(
                        "{line} {}",
                        crate::commands::rec::human_bytes(size)
                    ));
                }
            }
        });
        *self.slot() = Some(Watcher { stop, thread });
    }

    fn stop_watcher(&self) {
        let watcher = self.slot().take();
        if let Some(watcher) = watcher {
            watcher.stop.store(true, Ordering::Relaxed);
            let _ = watcher.thread.join();
        }
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Watcher>> {
        self.watcher
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The bytes written to `dest` so far, once there are any.
fn downloaded(dest: &Path) -> Option<u64> {
    std::fs::metadata(dest)
        .ok()
        .map(|meta| meta.len())
        .filter(|size| *size > 0)
}

/// Rewrite the stderr line with `line`; an empty one clears it.
pub(crate) fn paint(line: &str) {
    eprint!("\r\x1b[K{line}");
    let _ = std::io::stderr().flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_phase_reads_as_a_short_sentence() {
        let phases = [
            Phase::Checking(Channel::Stable),
            Phase::Publishing(Channel::Blood),
            Phase::Downloading {
                version: "v1.2.3".to_owned(),
                dest: PathBuf::from("/tmp/x"),
            },
            Phase::Verifying,
            Phase::Installing,
            Phase::HandingOff,
        ];
        let lines: Vec<String> = phases.iter().map(Phase::line).collect();
        assert_eq!(
            lines,
            [
                "checking the stable channel...",
                "the blood channel is being published just now; waiting...",
                "downloading phux v1.2.3...",
                "verifying the signature...",
                "installing...",
                "handing the server off...",
            ]
        );
    }

    /// Machine output never carries a progress line, terminal or not.
    #[test]
    fn json_never_shows_progress() {
        assert!(!TerminalProgress::wanted(true));
    }

    #[test]
    fn a_download_reports_its_size_only_once_bytes_arrive() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("archive");
        assert_eq!(downloaded(&dest), None);
        std::fs::write(&dest, b"").unwrap();
        assert_eq!(downloaded(&dest), None);
        std::fs::write(&dest, b"abc").unwrap();
        assert_eq!(downloaded(&dest), Some(3));
    }
}
