//! `phux upgrade` itself: the versions either side of the restart, and
//! what the verb prints.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_client::explain::server_pid;
use phux_client::whoami::{WhoamiError, fetch_on};
use phux_config::socket::is_line_two;

use super::{Consent, LiveUpgrade, UpgradeAck, drive, resolve_socket};
use crate::commands::report_no_server;
use crate::commands::server_target::ServerTarget;
use crate::commands::update::handoff::{Handoff, LEFT_IN_ONE};

/// How long the re-execed image has to resume and answer `whoami`.
const RESUME_WAIT: Duration = Duration::from_secs(10);

/// One `whoami` attempt's limit, and the pause between attempts.
const VERSION_ATTEMPT: Duration = Duration::from_secs(2);
const VERSION_POLL: Duration = Duration::from_millis(100);

impl LiveUpgrade<'_> {
    /// The server's version, asking until `patience` runs out (the re-execed
    /// image answers once it has resumed). `None` when it never answers or
    /// predates `whoami`.
    pub(super) fn server_version(&self, patience: Duration) -> Option<String> {
        #[cfg(feature = "line2")]
        if phux_config::socket::is_line_two(self.socket) {
            return self.version_of_two();
        }
        let deadline = Instant::now() + patience;
        loop {
            let fetch =
                async { fetch_on(&mut ServerTarget::local(self.socket).connect().await?).await };
            let attempt = self
                .runtime
                .block_on(async { tokio::time::timeout(VERSION_ATTEMPT, fetch).await });
            match attempt {
                Ok(Ok(fetched)) => return Some(fetched.record.server_version),
                Ok(Err(WhoamiError::Transport(_))) | Err(_) if Instant::now() < deadline => {
                    std::thread::sleep(VERSION_POLL);
                }
                _ => return None,
            }
        }
    }
}

/// `phux upgrade` — ask the running server to graceful-upgrade itself in place.
///
/// The server snapshots every pane, re-execs the on-disk binary, and re-adopts
/// the live PTYs, so the shells / editors / agents in every session survive
/// the binary update. Attached clients (including this one's siblings) see a
/// brief disconnect and reconnect. Transient refusals are retried briefly;
/// an older server blocked by agent sessions gets them closed with consent.
/// Exit codes: 0 on a clean ack or the expected re-exec disconnect, 1 on no
/// server, 2 on a server-side refusal.
///
/// This verb does not fetch anything. `phux update` is the user-facing command
/// that discovers, downloads, verifies, and installs a release and then calls
/// this one.
pub(crate) fn run_upgrade(
    socket: Option<PathBuf>,
    all: bool,
    close_agent_sessions: bool,
    json: bool,
) -> ExitCode {
    // Machine output never prompts; the flag still grants the recovery.
    let consent = if json && !close_agent_sessions {
        Consent::Advise
    } else {
        Consent::detect(close_agent_sessions)
    };
    if all {
        return super::all::run(socket.as_deref(), consent, json);
    }
    let (socket_path, explicit) = resolve_socket(socket);
    if !is_line_two(&socket_path) && server_pid(&socket_path).is_some() {
        return left_alone(&socket_path, json);
    }
    let mut previous_version = None;
    let mut version = None;
    let outcome = LiveUpgrade::new(&socket_path, json).and_then(|mut env| {
        env.await_exec = true;
        previous_version = env.server_version(Duration::ZERO);
        let ack = drive(&mut env, consent, explicit.as_deref())?;
        if ack == UpgradeAck::Upgrading {
            version = env.server_version(RESUME_WAIT);
        }
        Ok(ack)
    });

    match outcome {
        Ok(UpgradeAck::Upgrading) if json => crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "result": "upgrading",
            "socket": socket_path.display().to_string(),
            "previous_version": previous_version,
            "version": version,
        })),
        Ok(UpgradeAck::Upgrading) => {
            let (line, unchanged) = restart_line(previous_version.as_deref(), version.as_deref());
            ok!("{line}");
            if unchanged {
                hint!("nothing was downloaded; `phux update` installs a newer release");
            }
            ExitCode::SUCCESS
        }
        Ok(UpgradeAck::Refused(message)) => {
            error!("upgrade refused: {message}");
            ExitCode::from(2)
        }
        Ok(UpgradeAck::Unexpected(message)) => {
            error!("{message}");
            ExitCode::from(2)
        }
        Err(err) => report_no_server(&err, &socket_path, "upgrade"),
    }
}

/// A 1.x server is no fault, and nothing that this phux could upgrade.
fn left_alone(socket: &Path, json: bool) -> ExitCode {
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "result": Handoff::LeftAlone.as_str(),
            "socket": socket.display().to_string(),
        }));
    }
    outln!("{LEFT_IN_ONE}");
    ExitCode::SUCCESS
}

/// What `phux upgrade` says after the ack, and whether the version may be
/// unchanged. This verb fetches nothing, so the version changes only if a
/// newer binary was already installed.
pub(super) fn restart_line(previous: Option<&str>, version: Option<&str>) -> (String, bool) {
    const SAID: &str = "server restarted on the binary installed on disk";
    const KEPT: &str = "sessions preserved";
    match (previous, version) {
        (Some(previous), Some(version)) if previous != version => (
            format!("{SAID}: phux {previous} -> {version}; {KEPT}"),
            false,
        ),
        (Some(_), Some(version)) => (
            format!("{SAID}, still phux {version} (no newer binary was installed); {KEPT}"),
            true,
        ),
        (None, Some(version)) => (format!("{SAID}, now phux {version}; {KEPT}"), true),
        (Some(previous), None) => (
            format!(
                "server restarting on the binary installed on disk (was phux {previous}); {KEPT}"
            ),
            true,
        ),
        (None, None) => (
            format!("server restarting on the binary installed on disk; {KEPT}"),
            true,
        ),
    }
}
