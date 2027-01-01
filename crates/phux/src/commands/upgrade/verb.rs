//! `phux upgrade` itself: the versions either side of the restart, and
//! what the verb prints.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::attach::AttachError;
use phux_client::blocks::Runs;
use phux_config::socket::default_socket_path;

use super::{LiveUpgrade, UpgradeAck, request_with_retry};
use crate::commands::report_no_server;
use crate::commands::update::handoff::{Handoff, LEFT_IN_ONE, NOTHING_LOST};
use crate::commands::verbs::old;

/// `phux upgrade` — ask the running server to graceful-upgrade itself in place.
///
/// The server snapshots every pane, re-execs the on-disk binary, and re-adopts
/// the live PTYs, so the shells / editors / agents in every session survive
/// the binary update. Attached clients (including this one's siblings) see a
/// brief disconnect and reconnect. Transient refusals are retried briefly;
/// Exit codes: 0 when the installed program serves, 1 on no server, 2 on a
/// server-side refusal, and when the server went on with the program before.
///
/// This verb does not fetch anything. `phux update` is the user-facing command
/// that discovers, downloads, verifies, and installs a release and then calls
/// this one.
pub(crate) fn run_upgrade(socket: Option<PathBuf>, all: bool, json: bool) -> ExitCode {
    if all {
        return super::all::run(socket.as_deref(), json);
    }
    let socket_path = socket.unwrap_or_else(default_socket_path);
    if Runs::at(&socket_path).is_other() {
        return left_alone(&socket_path, json);
    }
    let mut previous_version = None;
    let mut version = None;
    let outcome = LiveUpgrade::new(&socket_path, json).and_then(|mut env| {
        previous_version = env.version();
        let ack = request_with_retry(&mut env)?;
        if matches!(ack, UpgradeAck::Upgrading | UpgradeAck::WentBack(_)) {
            version = env.version();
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
        Ok(UpgradeAck::WentBack(told)) => {
            if json {
                let _ = crate::output::json(&serde_json::json!({
                    "schema_version": 1,
                    "result": Handoff::WentBack(String::new()).as_str(),
                    "detail": told,
                    "socket": socket_path.display().to_string(),
                    "previous_version": previous_version,
                    "version": version,
                }));
            } else {
                error!("{told}");
                hint!("{NOTHING_LOST}");
            }
            ExitCode::from(2)
        }
        Ok(UpgradeAck::Refused(message)) => {
            error!("upgrade refused: {message}");
            ExitCode::from(2)
        }
        Ok(UpgradeAck::Unexpected(message)) => {
            error!("{message}");
            ExitCode::from(2)
        }
        Err(AttachError::Io(why)) if old::is_nobody(&why) => {
            old::none_answers(&socket_path).emit(json)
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
