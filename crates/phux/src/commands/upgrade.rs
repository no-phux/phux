//! `phux upgrade` and the client-side upgrade driver `phux update` shares.
//!
//! A transient refusal (the tree moved, the aggregate deadline passed) is asked
//! again on a short bounded backoff; anything else is final.

use std::path::Path;
use std::time::Duration;

use phux_client::attach::AttachError;

use crate::commands::cli_runtime;
use crate::output::Severity;

/// What a server said when asked to graceful-upgrade.
///
/// Re-exported from [`phux_client::upgrade`] (the wire round trip) so `phux
/// update` can drive the same primitive after it has put a new binary on
/// disk, without duplicating the "a disconnect right after the ack is
/// success" subtlety. `phux upgrade` remains the low-level verb: it re-execs
/// whatever is already on disk and discovers, downloads, and verifies
/// nothing.
pub(crate) use phux_client::upgrade::UpgradeAck;

/// The pauses between attempts after a transient refusal: four attempts
/// spread over five seconds, long enough for an exit watcher to reap a pane
/// or a tree edit to settle, short enough to stay an interactive command.
pub(crate) const TRANSIENT_BACKOFF: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_millis(1500),
    Duration::from_millis(3000),
];

/// Server refusals that ask the caller to try again: `TreeChanged` and
/// `PaneExiting` say so, and `HandoffDeadline` is the same race measured by
/// the clock.
const TRANSIENT_MARKERS: [&str; 2] = [
    "retry the upgrade",
    "did not complete within the aggregate deadline",
];

/// What a refusal permits the driver to do about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefusalClass {
    /// A race the server expects to clear; asking again shortly succeeds.
    Transient,
    /// Asking again cannot help until something else changes.
    Fatal,
}

/// Classify a server's refusal message.
pub(crate) fn classify(message: &str) -> RefusalClass {
    if TRANSIENT_MARKERS
        .iter()
        .any(|marker| message.contains(marker))
    {
        RefusalClass::Transient
    } else {
        RefusalClass::Fatal
    }
}

/// The server and the person the driver talks to, behind one seam so the
/// policy is tested without a socket, a clock, or a terminal.
pub(crate) trait UpgradeEnv {
    /// Send one `UPGRADE` and classify the reply.
    fn send_upgrade(&mut self) -> Result<UpgradeAck, AttachError>;
    /// Wait out one backoff step.
    fn sleep(&mut self, delay: Duration);
    /// Tell the person one line (stderr); silent for machine output.
    fn say(&mut self, severity: Severity, line: &str);
}

/// Ask for an upgrade, retrying transient refusals on [`TRANSIENT_BACKOFF`].
/// One progress line is said before the first retry; a fatal refusal or a
/// transport failure ends the attempt at once.
pub(crate) fn request_with_retry(env: &mut dyn UpgradeEnv) -> Result<UpgradeAck, AttachError> {
    let mut ack = env.send_upgrade()?;
    for (attempt, delay) in TRANSIENT_BACKOFF.iter().enumerate() {
        let UpgradeAck::Refused(message) = &ack else {
            return Ok(ack);
        };
        if classify(message) != RefusalClass::Transient {
            return Ok(ack);
        }
        if attempt == 0 {
            let budget: Duration = TRANSIENT_BACKOFF.iter().sum();
            env.say(
                Severity::Info,
                &format!(
                    "server not ready to hand off ({message}); retrying for up to {}s",
                    budget.as_secs()
                ),
            );
        }
        env.sleep(*delay);
        ack = env.send_upgrade()?;
    }
    Ok(ack)
}

/// The live [`UpgradeEnv`]: one local server, one runtime, stderr, and the
/// terminal.
pub(crate) struct LiveUpgrade<'a> {
    socket: &'a Path,
    runtime: tokio::runtime::Runtime,
    quiet: bool,
}

impl<'a> LiveUpgrade<'a> {
    /// A driver environment for the server at `socket`. `quiet` keeps stderr
    /// clean for machine output.
    pub(crate) fn new(socket: &'a Path, quiet: bool) -> Result<Self, AttachError> {
        let runtime = cli_runtime().map_err(|_| {
            AttachError::Io(std::io::Error::other(
                "could not build a tokio runtime for the upgrade request",
            ))
        })?;
        Ok(Self {
            socket,
            runtime,
            quiet,
        })
    }
}

impl UpgradeEnv for LiveUpgrade<'_> {
    fn send_upgrade(&mut self) -> Result<UpgradeAck, AttachError> {
        self.send()
    }

    fn sleep(&mut self, delay: Duration) {
        std::thread::sleep(delay);
    }

    fn say(&mut self, severity: Severity, line: &str) {
        if !self.quiet {
            crate::output::diagnostic(severity, format_args!("{line}"));
        }
    }
}

impl LiveUpgrade<'_> {
    /// Ask a yes or no question; `true` only on an explicit yes.
    fn confirm(&self, action: &str) -> bool {
        !self.quiet && super::confirm::confirmed(false, action).is_ok()
    }
}

/// Ask the server at `socket_path` to graceful-upgrade in place, once, with
/// no retry: the attach-time skew reconciliation stays best-effort.
pub(crate) fn request_upgrade(socket_path: &Path) -> Result<UpgradeAck, AttachError> {
    LiveUpgrade::new(socket_path, true)?.send_upgrade()
}

/// The version of the server at `socket_path`, in its own words. Nothing when
/// it is not one of 2.0, or does not answer.
pub(crate) fn version_of(socket_path: &Path) -> Option<String> {
    LiveUpgrade::new(socket_path, true).ok()?.version()
}

pub(crate) mod all;
mod ask;
mod back;
mod verb;
pub(crate) use verb::run_upgrade;

#[cfg(test)]
mod tests;
