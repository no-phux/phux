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
    /// `ConnectionRefused` or `NotFound`: nothing is listening.
    Dead,
    /// Any other failure. Not a dead socket.
    Other,
}

/// Classify `err` for doctor. A live incompatible server is never [`SocketFailure::Dead`].
pub(crate) fn socket_failure(socket: &Path, err: &AttachError, pid: Option<i32>) -> SocketFailure {
    if let AttachError::IncompatibleProtocol(message) = err {
        SocketFailure::Incompatible(other_version_lines(socket, message, pid))
    } else if err.is_no_server() {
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
    super::json_err::report_no_server(crate::json_output_requested(), err, socket_path, verb)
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
    let refusal = json_err::transport_refusal(err, socket_path, verb, pid);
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
<<<<<<< HEAD
||||||| bde7d2f5b

/// Print an `AttachError` as a one-line, actionable message on stderr.
pub(crate) fn print_attach_error(err: &AttachError, socket_path: &Path, session: &str) {
    crate::output::error_block(
        attach_error_lines(
            err,
            socket_path,
            session,
            &phux_server::telemetry::default_client_log_path(),
            recovery_pid(err, socket_path),
        )
        .iter()
        .map(String::as_str),
    );
}

/// The lines [`print_attach_error`] prints, pure so tests can pin every arm.
///
/// The first three arms are self-explaining (each names its own remedy or
/// cause), so they stay single-line. `Disconnected` gets its own arm:
/// the server vanished mid-session, so the remedy is its
/// log and doctor, not this client's. The fallthrough —
/// `Protocol`/`Terminal`/`Ghostty`/… — is where the sentence alone was a
/// dead end: those failures leave their reason in this
/// client's own log, and a `Protocol` error in particular usually means the
/// binaries disagree, so the remedy block names the client log, `phux
/// doctor`, and this client's protocol triple for the comparison.
pub(super) fn attach_error_lines(
    err: &AttachError,
    socket_path: &Path,
    _session: &str,
    client_log: &Path,
    pid: Option<i32>,
) -> Vec<String> {
    match err {
        err if err.is_no_server() => {
            vec![format!(
                "no server at {}. Start one with: phux server --ensure",
                socket_path.display()
            )]
        }
        AttachError::Refused(message) | AttachError::NoSession(message) => {
            vec![format!("server refused attach: {message}")]
        }
        AttachError::Io(io_err) => {
            let mut lines = vec![json_err::unreachable_socket_message(
                "attach",
                io_err,
                socket_path,
            )];
            lines.extend(json_err::socket_denied_remedy(io_err, socket_path));
            lines.push("run `phux doctor` for a health check".to_owned());
            lines
        }
        // A mid-session disconnect outside the reconnect window (e.g. `phux
        // new`'s attach tail): the reason lives in the server log.
        AttachError::Disconnected => vec![
            "the server closed the connection unexpectedly".to_owned(),
            format!(
                "server log: {}",
                phux_config::instance::server_log_path().display()
            ),
            "run `phux doctor` for a health check".to_owned(),
        ],
        AttachError::IncompatibleProtocol(message) => {
            other_version_lines(socket_path, message, pid)
        }
        other => {
            let version = phux_protocol::PROTOCOL_VERSION;
            vec![
                format!("attach failed: {other}"),
                format!("client log: {}", client_log.display()),
                format!(
                    "run `phux doctor` for a health check (client protocol {}.{}.{})",
                    version.major, version.minor, version.patch,
                ),
            ]
        }
    }
}
=======

/// Print an `AttachError` as a one-line, actionable message on stderr.
pub(crate) fn print_attach_error(err: &AttachError, socket_path: &Path, session: &str) {
    crate::output::error_block(
        attach_error_lines(
            err,
            socket_path,
            session,
            &phux_server::telemetry::default_client_log_path(),
            recovery_pid(err, socket_path),
        )
        .iter()
        .map(String::as_str),
    );
}

/// The lines [`print_attach_error`] prints, pure so tests can pin every arm.
///
/// The first three arms are self-explaining (each names its own remedy or
/// cause), so they stay single-line. `Disconnected` gets its own arm:
/// the server vanished mid-session, so the remedy is its
/// log and doctor, not this client's. The fallthrough —
/// `Protocol` and others — is where the sentence alone was a
/// dead end: those failures leave their reason in this
/// client's own log, and a `Protocol` error in particular usually means the
/// binaries disagree, so the remedy block names the client log, `phux
/// doctor`, and this client's protocol triple for the comparison.
pub(super) fn attach_error_lines(
    err: &AttachError,
    socket_path: &Path,
    _session: &str,
    client_log: &Path,
    pid: Option<i32>,
) -> Vec<String> {
    match err {
        err if err.is_no_server() => {
            vec![format!(
                "no server at {}. Start one with: phux server --ensure",
                socket_path.display()
            )]
        }
        AttachError::Refused(message) | AttachError::NoSession(message) => {
            vec![format!("server refused attach: {message}")]
        }
        AttachError::Io(io_err) => {
            let mut lines = vec![json_err::unreachable_socket_message(
                "attach",
                io_err,
                socket_path,
            )];
            lines.extend(json_err::socket_denied_remedy(io_err, socket_path));
            lines.push("run `phux doctor` for a health check".to_owned());
            lines
        }
        // A mid-session disconnect outside the reconnect window (e.g. `phux
        // new`'s attach tail): the reason lives in the server log.
        AttachError::Disconnected => vec![
            "the server closed the connection unexpectedly".to_owned(),
            format!(
                "server log: {}",
                phux_config::instance::server_log_path().display()
            ),
            "run `phux doctor` for a health check".to_owned(),
        ],
        AttachError::IncompatibleProtocol(message) => {
            other_version_lines(socket_path, message, pid)
        }
        other => {
            let version = phux_protocol::PROTOCOL_VERSION;
            vec![
                format!("attach failed: {other}"),
                format!("client log: {}", client_log.display()),
                format!(
                    "run `phux doctor` for a health check (client protocol {}.{}.{})",
                    version.major, version.minor, version.patch,
                ),
            ]
        }
    }
}
>>>>>>> origin/bloodtui/switch-d
