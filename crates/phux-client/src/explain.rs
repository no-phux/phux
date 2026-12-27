//! Sentences for server replies the client did not expect.
//!
//! The server's own `Error` message verbatim, or, for a reply kind this
//! client cannot interpret, a version-skew pointer to `phux doctor`; never a
//! `Debug` dump of a wire enum.

pub use phux_client_runtime::session::unexpected_reply;
use std::path::Path;

use phux_client_core::other_major::{Older, older_side};
use phux_protocol::PROTOCOL_VERSION;
use phux_protocol::wire::frame::CommandResult;

/// Explain a [`CommandResult`] a caller did not expect, attributed to `verb`:
/// `"{verb} failed: {message}"` for an `Error`, else [`unexpected_reply`].
#[must_use]
pub(crate) fn explain_unexpected(verb: &str, result: &CommandResult) -> String {
    match result {
        CommandResult::Error { message, .. } => format!("{verb} failed: {message}"),
        _ => unexpected_reply(verb),
    }
}

/// Explain a request withheld because the server does not advertise the
/// `feature` bit it needs: the server is older than this client, so the
/// remedy is `phux upgrade`, which hands it this phux in place.
#[must_use]
pub fn server_too_old(what: &str, feature: &str) -> String {
    format!(
        "the server is too old for {what} (it does not advertise {feature}), so nothing was \
         sent; run `phux upgrade` to hand it this phux, then retry"
    )
}

/// Lines for a live server that speaks another protocol than this binary.
///
/// `message` is the server's refusal, which says which side is older. `pid` is
/// the socket owner's, named for an old server only. Nothing here suggests
/// stopping a server: that ends every program running in it.
#[must_use]
pub fn other_version_lines(socket: &Path, message: &str, pid: Option<i32>) -> Vec<String> {
    let ours = PROTOCOL_VERSION.major;
    let socket = socket.display();
    match older_side(message) {
        Older::Client(major) => vec![
            format!(
                "this phux is older than the server on {socket}: it speaks protocol {ours}, the \
                 server {major}"
            ),
            "the server is fine, and everything in it keeps running".to_owned(),
            UPDATE_HERE.to_owned(),
            "if phux is updated already, start this program again: it keeps the version it \
             started with"
                .to_owned(),
        ],
        Older::Server(major) => vec![
            format!(
                "the server on {socket} is older than this phux: it speaks protocol {major}, this \
                 phux {ours}"
            ),
            "everything in it keeps running, and the phux that started it can still open it"
                .to_owned(),
            "it changes to a newer phux only when it restarts, which ends what runs in it, so \
             finish there first"
                .to_owned(),
            pid.filter(|pid| *pid > 0).map_or_else(
                || {
                    format!(
                        "server log: {}",
                        phux_config::instance::server_log_path().display()
                    )
                },
                |pid| {
                    format!(
                        "server process: {pid}; log: {}",
                        phux_config::instance::server_log_path().display()
                    )
                },
            ),
        ],
        Older::Unknown => vec![
            format!("the server on {socket} and this phux can't talk to each other: {message}"),
            "everything in it keeps running".to_owned(),
            "update whichever is older: `phux update` updates this phux, `phux upgrade` hands \
             the server this phux and keeps every pane"
                .to_owned(),
        ],
    }
}

/// How this copy of phux is updated.
const UPDATE_HERE: &str =
    "update phux here: `phux update`, or the package manager that installed it";

/// The one-line advice for a server on another machine, `name`.
#[must_use]
pub fn other_version_remedy(name: &str, message: &str) -> String {
    match older_side(message) {
        Older::Client(_) => format!("phux on {name} is newer than this one; {UPDATE_HERE}"),
        Older::Server(_) => format!("phux on {name} is older than this one; update it there"),
        Older::Unknown => format!("update phux on {name} or here, whichever is older"),
    }
}

/// The owner pid proven by this socket's peer credentials, when available.
///
/// Peer credentials are an OS fact available on connect, before `HELLO`.
/// `Connection::connect` drops them when `HELLO` is refused, so this dials
/// the socket without a handshake. A live same-uid health-log pid does not
/// prove socket ownership: it may name another profile or a reused pid.
#[must_use]
pub fn server_pid(socket: &Path) -> Option<i32> {
    peer_pid(socket)
}

/// Pid from the socket's peer credentials, or `None` when nothing is listening
/// or the platform omits the pid.
///
/// The dial is a standard-library connect, so it does not wait on `HELLO`.
/// Credentials are read through tokio, which is the stable `SO_PEERCRED` /
/// `LOCAL_PEEREPID` path (`std`'s `peer_cred` is still unstable). That read
/// needs a reactor: use the one already running, or a private current-thread
/// runtime when the caller is synchronous.
#[must_use]
pub fn peer_pid(socket: &Path) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let stream = UnixStream::connect(socket).ok()?;
        stream.set_nonblocking(true).ok()?;
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio_peer_pid(stream)
        } else {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .build()
                .ok()?;
            runtime.block_on(async move { tokio_peer_pid(stream) })
        }
    }
    #[cfg(not(unix))]
    {
        let _ = socket;
        None
    }
}

/// `SO_PEERCRED` / `LOCAL_PEEREPID` on a connected stream. The caller has a
/// tokio reactor entered. A peer uid other than `getuid` is not ours, so
/// the pid is not safe to print in `kill`.
#[cfg(unix)]
fn tokio_peer_pid(stream: std::os::unix::net::UnixStream) -> Option<i32> {
    let cred = tokio::net::UnixStream::from_std(stream)
        .ok()?
        .peer_cred()
        .ok()?;
    let pid = cred.pid()?;
    (pid > 0 && cred.uid() == our_uid()).then_some(pid)
}

#[cfg(unix)]
fn our_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

#[cfg(test)]
mod tests {
    use phux_protocol::wire::frame::{CommandValue, ErrorCode};

    use super::*;

    #[test]
    fn error_message_passes_through_verbatim() {
        let result = CommandResult::Error {
            code: ErrorCode::TerminalNotFound,
            message: "pane @9 does not exist".to_owned(),
        };
        assert_eq!(
            explain_unexpected("kill", &result),
            "kill failed: pane @9 does not exist",
        );
    }

    #[test]
    fn server_too_old_names_the_feature_and_the_upgrade() {
        let sentence = server_too_old("kill --server", "SHUTDOWN");
        assert!(sentence.contains("too old for kill --server"), "{sentence}");
        assert!(sentence.contains("SHUTDOWN"), "{sentence}");
        assert!(sentence.contains("`phux upgrade`"), "{sentence}");
    }

    /// An unknown reply kind names `phux doctor` and the protocol triple,
    /// and never leaks a `Debug` render.
    #[test]
    fn unknown_kind_names_doctor_and_the_protocol_triple() {
        let triple = format!(
            "client protocol {}.{}.{}",
            PROTOCOL_VERSION.major, PROTOCOL_VERSION.minor, PROTOCOL_VERSION.patch,
        );
        for sentence in [
            explain_unexpected(
                "GET_STATE",
                &CommandResult::OkWith(CommandValue::Bytes(vec![1, 2, 3])),
            ),
            explain_unexpected("GET_STATE", &CommandResult::Ok),
        ] {
            assert!(
                sentence.contains("unexpected GET_STATE reply"),
                "{sentence}"
            );
            assert!(sentence.contains("run `phux doctor`"), "{sentence}");
            assert!(sentence.contains(&triple), "{sentence}");
            assert!(!sentence.contains('{'), "{sentence}");
        }
    }

    /// What a 2.0 server answers a 1.x client, word for word.
    const NEWER: &str = "incompatible protocol: client offered 1.4.0, server requires 2.x; update \
                         phux there; a program started before an update keeps the old version \
                         until it is started again";
    const OLDER: &str = "incompatible protocol: client offered 1.4.0, server requires 0.9.x; \
                         update the phux server so protocol major.minor match";

    /// Whichever side is older, the advice names it and never how to end the
    /// server's programs.
    #[test]
    fn another_version_is_told_which_side_to_update_and_never_to_stop_the_server() {
        let socket = Path::new("/tmp/phux.sock");
        for (message, says) in [
            (
                NEWER,
                &["this phux is older than the server", "`phux update`"][..],
            ),
            (OLDER, &["the server on /tmp/phux.sock is older", "4242"]),
            (
                "no session records",
                &["`phux upgrade`", "no session records"],
            ),
        ] {
            let text = other_version_lines(socket, message, Some(4242)).join("\n");
            for part in says {
                assert!(text.contains(part), "{part}: {text}");
            }
            assert!(text.contains("keeps running"), "{text}");
            for word in ["kill", "stop", "lsof", "stale", "remove"] {
                assert!(!text.contains(word), "{word}: {text}");
            }
        }
        let newer = other_version_lines(socket, NEWER, Some(4242)).join("\n");
        assert!(!newer.contains("4242"), "{newer}");
        let older = other_version_lines(socket, OLDER, Some(0)).join("\n");
        assert!(!older.contains("process"), "{older}");
    }

    #[test]
    fn a_remote_of_another_version_names_the_machine_to_update() {
        let newer = other_version_remedy("studio", NEWER);
        assert!(newer.contains("`phux update`"), "{newer}");
        let older = other_version_remedy("studio", OLDER);
        assert!(older.contains("update it there"), "{older}");
    }

    #[cfg(unix)]
    struct SocketOwner(std::process::Child);

    #[cfg(unix)]
    impl SocketOwner {
        fn start(socket: &Path, profile: &str) -> Self {
            let directory = socket.parent().expect("socket directory");
            let child =
                std::process::Command::new(std::env::current_exe().expect("test executable"))
                    .args([
                        "--exact",
                        "explain::tests::socket_owner_fixture",
                        "--ignored",
                    ])
                    .env("PHUX_RECOVERY_TEST_SOCKET", socket)
                    .env("PHUX_PROFILE", profile)
                    .env("HOME", directory)
                    .env("XDG_STATE_HOME", directory.join("state"))
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .expect("socket owner child");
            let owner = Self(child);
            // bind(2) creates the path before listen(2). Don't consume the
            // fixture's single accept with a readiness connection, either.
            let ready = socket.with_extension("ready");
            for _ in 0..200 {
                if ready.exists() {
                    return owner;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("socket owner not listening on {}", socket.display());
        }
    }

    #[cfg(unix)]
    impl Drop for SocketOwner {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A private child process gives two sockets genuinely different peer pids.
    #[cfg(unix)]
    #[test]
    #[ignore = "invoked only by the socket-owner regression test"]
    fn socket_owner_fixture() -> std::io::Result<()> {
        let Some(socket) = std::env::var_os("PHUX_RECOVERY_TEST_SOCKET") else {
            return Ok(());
        };
        let socket = Path::new(&socket);
        let state = phux_config::instance::state_dir();
        std::fs::create_dir_all(&state).expect("private state");
        std::fs::write(
            state.join("server-starts.log"),
            format!("100 {} 0.9.0\n", std::process::id()),
        )
        .expect("private health log");
        assert_eq!(
            server_pid(&socket.with_extension("missing")),
            None,
            "a live same-uid health-record pid is not proof of socket ownership"
        );
        let listener = std::os::unix::net::UnixListener::bind(socket).expect("bind child socket");
        std::fs::write(socket.with_extension("ready"), b"")?;
        // Keep this probe connected: macOS can no longer report peer credentials
        // once the remote stream has closed. The parent reaps this fixture.
        let (_peer, _) = listener.accept().expect("accept owner probe");
        loop {
            std::thread::park();
        }
    }

    #[cfg(unix)]
    #[test]
    fn server_pid_names_only_the_owner_of_each_supplied_socket() {
        let directory = tempfile::tempdir().expect("private directory");
        let socket_a = directory.path().join("a.sock");
        let socket_b = directory.path().join("b.sock");
        let owner_a = SocketOwner::start(&socket_a, "recovery-a");
        let owner_b = SocketOwner::start(&socket_b, "recovery-b");
        let pid_a = i32::try_from(owner_a.0.id()).expect("positive pid");
        let pid_b = i32::try_from(owner_b.0.id()).expect("positive pid");
        assert_ne!(pid_a, pid_b);
        assert_eq!(server_pid(&socket_a), Some(pid_a));
        assert_eq!(server_pid(&socket_b), Some(pid_b));
        assert_eq!(server_pid(&directory.path().join("missing.sock")), None);
    }
}
