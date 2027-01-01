//! The connect-failure diagnostics every verb prints: "no server" and
//! attach errors, each ending with its remedy.

use std::path::Path;
use std::process::ExitCode;

use phux_client::attach::{AttachError, is_incompatible_protocol};
use phux_client::contract::START_SERVER_REMEDY;
use phux_client::explain::other_version_lines;

use crate::commands::json_err;

/// Hint for a socket file with nothing listening.
pub(crate) const STALE_SOCKET_HINT: &str =
    "the socket may be stale — remove it and start a fresh server";

/// Hint when a socket answered, or failed, for a reason that is not a dead
/// socket and not an old protocol. Never calls the socket stale.
pub(crate) const UNANSWERED_SOCKET_HINT: &str = "see the server log for why this request failed";

/// How a socket probe failed, for `phux doctor`.
pub(crate) enum SocketFailure {
    /// A live server of another version. `lines` says which side to update.
    Incompatible(Vec<String>),
    /// `ConnectionRefused` or `NotFound`: nothing is listening on
    /// the socket. What is no socket is never called stale: it stays.
    Dead,
    /// Any other failure. Not a dead socket.
    Other,
}

/// Classify `err` for doctor. A live incompatible server is never [`SocketFailure::Dead`].
pub(crate) fn socket_failure(socket: &Path, err: &AttachError, pid: Option<i32>) -> SocketFailure {
    if let AttachError::IncompatibleProtocol(message) = err {
        SocketFailure::Incompatible(other_version_lines(socket, message, pid))
    } else if err.is_no_server() && phux_config::socket::not_a_socket(socket).is_none() {
        SocketFailure::Dead
    } else {
        SocketFailure::Other
    }
}

/// The server pid when `err` is an incompatible protocol, otherwise `None`.
pub(crate) fn recovery_pid(err: &AttachError, socket: &Path) -> Option<i32> {
    is_incompatible_protocol(err)
        .then(|| server_pid(socket))
        .flatten()
}

/// Peer credentials for this socket only; a live health-log pid may belong
/// to another profile or a different process after pid reuse.
pub(crate) fn server_pid(socket: &Path) -> Option<i32> {
    phux_client::explain::server_pid(socket)
}

/// Print a "no server" diagnostic for a connect-time error, or a generic
/// one otherwise. Returns the failure exit code for the caller to bubble.
pub(crate) fn report_no_server(err: &AttachError, socket_path: &Path, verb: &str) -> ExitCode {
    // The same lines for a person; under `--json`, the `no_server` document.
    super::no_server::report_no_server(crate::json_output_requested(), err, socket_path, verb)
}

/// The lines [`report_no_server`] prints, against this process's server log.
pub(crate) fn report_lines(err: &AttachError, socket_path: &Path, verb: &str) -> Vec<String> {
    no_server_lines(
        err,
        socket_path,
        verb,
        &phux_config::instance::server_log_path(),
        recovery_pid(err, socket_path),
    )
}

/// The lines [`report_no_server`] prints, pure so tests can pin every arm
/// without capturing stderr (the `session_lines` pattern in `ls.rs`).
///
/// Continuation lines are indented two spaces so the remedy block reads as
/// one diagnostic, not four independent errors.
pub(super) fn no_server_lines(
    err: &AttachError,
    socket_path: &Path,
    verb: &str,
    server_log: &Path,
    pid: Option<i32>,
) -> Vec<String> {
    if let AttachError::IncompatibleProtocol(message) = err {
        return other_version_lines(socket_path, message, pid);
    }
    let refusal = phux_client::contract::transport_refusal(err, socket_path, verb, pid);
    let mut lines = vec![refusal.message];
    // A refusal whose message carries its own fix (an over-long socket
    // path) has no remedy, and the log and health check would not help.
    if refusal.remedy.is_empty() {
        return lines;
    }
    if refusal.code == json_err::codes::NO_SERVER {
        lines.push(START_SERVER_REMEDY.to_owned());
    }
    if let AttachError::Io(io_err) = err {
        lines.extend(json_err::socket_denied_remedy(io_err, socket_path));
    }
    lines.push(format!("server log: {}", server_log.display()));
    lines.push("run `phux doctor` for a health check".to_owned());
    lines
}
