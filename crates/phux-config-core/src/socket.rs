//! Default Unix-domain-socket path resolution and liveness probing.
//!
//! Lives outside `phux-server` so thin consumers (the MCP adapter, CLI
//! verbs) agree with the daemon on one socket location.

use std::ffi::OsString;
use std::io;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use crate::{guard, instance};

mod denied;
mod line_two;
mod path_len;
mod shared_tmp;
pub use denied::denied_remedy;
pub use line_two::{DEFAULT_SOCKET, LINE_ONE_SOCKET, LINE_TWO_SOCKET, is_line_two};
/// What the socket of a server can be called.
#[cfg(unix)]
const BOTH: [&str; 2] = [LINE_ONE_SOCKET, LINE_TWO_SOCKET];

pub use path_len::{MAX_SOCKET_PATH_LEN, path_too_long, path_too_long_message};
pub use shared_tmp::refuse_shared_tmp;

/// Resolve the default Unix-domain-socket path.
///
/// Precedence (the daemon binds this; every consumer connects to it):
/// 1. `$PHUX_SOCKET` if set — an explicit `--socket` flag still overrides it
///    at the call sites that take one;
/// 2. the profile-scoped runtime directory ([`instance::runtime_dir`]), which
///    is `$XDG_RUNTIME_DIR/phux[-<profile>]`, `/run/user/<uid>/phux[-<profile>]`,
///    or `/tmp/phux-$USER[-<profile>]`.
///
/// The profile suffix is what keeps a development build off the production
/// socket; see [`instance`]. A dev build skips a `$PHUX_SOCKET` naming the
/// production socket: every phux pane exports it, so honouring it would make
/// each `cargo run` inside a pane trip [`refuse_dev_on_production`] instead of
/// starting the dev server.
#[must_use]
#[cfg(not(windows))]
pub fn default_socket_path() -> PathBuf {
    let dev = instance::build_kind() == instance::BuildKind::Dev;
    inherited_socket(std::env::var_os("PHUX_SOCKET"), dev).unwrap_or_else(profile_socket_path)
}

/// A native Windows runtime path, not an inherited Linux coordinator socket.
/// WSL transports carry their Linux socket path explicitly.
#[must_use]
#[cfg(windows)]
pub fn default_socket_path() -> PathBuf {
    profile_socket_path()
}

/// This profile's socket with no `$PHUX_SOCKET`: where a server started by
/// the init system listens unless its unit pins another path.
#[must_use]
pub fn profile_socket_path() -> PathBuf {
    instance::runtime_dir().join(DEFAULT_SOCKET)
}

/// Whether two paths name one socket, through symlinked directories (`/tmp`
/// is `/private/tmp` on macOS).
#[must_use]
pub fn same_socket(a: &Path, b: &Path) -> bool {
    guard::same_path(a, b)
}

#[cfg(not(windows))]
fn inherited_socket(env: Option<OsString>, dev: bool) -> Option<PathBuf> {
    // Empty is as good as not set, as for every other variable.
    let path = PathBuf::from(env.filter(|path| !path.is_empty())?);
    let production = production_socket_candidates()
        .iter()
        .any(|candidate| guard::same_path(&path, candidate));
    (!(dev && production)).then_some(path)
}

/// Where the day-to-day installation's sockets can live on this machine: that
/// of a 1.x server and that of a 2.0 one, which may run side by side.
///
/// Deliberately not "the default profile's path in this environment": test
/// harnesses pin `PHUX_PROFILE=default` inside a sandboxed `XDG_RUNTIME_DIR`
/// to exercise the released layout, and that sandbox is not production. So
/// this names the real locations: the `/tmp/phux-$USER` fallback, the
/// `XDG_RUNTIME_DIR` a login session provides (`/run/user/<uid>`), and an
/// inherited `XDG_RUNTIME_DIR` unless it sits inside the temp directory.
#[must_use]
#[cfg(unix)]
pub fn production_socket_candidates() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from(format!(
        "/tmp/phux-{}",
        instance::user_segment()
    ))];
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(dir);
        if !guard::is_inside(&dir, &std::env::temp_dir()) {
            dirs.push(dir.join("phux"));
        }
    }
    let in_it = |dir: PathBuf| BOTH.map(|name| dir.join(name));
    dirs.into_iter().flat_map(in_it).collect()
}

/// A native non-Unix client owns no Unix coordinator socket on this OS.
#[must_use]
#[cfg(not(unix))]
pub const fn production_socket_candidates() -> Vec<PathBuf> {
    Vec::new()
}

/// A server in a login session's runtime directory, `/run/user/<uid>/phux`.
#[cfg(unix)]
fn is_login_runtime_socket(socket: &Path) -> bool {
    let Ok(rest) = socket.strip_prefix("/run/user") else {
        return false;
    };
    let mut parts = rest.iter();
    let numeric_uid = parts
        .next()
        .and_then(|uid| uid.to_str())
        .is_some_and(|uid| !uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit()));
    let of_a_server = |name| parts.as_path() == Path::new("phux").join(name);
    numeric_uid && BOTH.into_iter().any(of_a_server)
}

#[cfg(not(unix))]
const fn is_login_runtime_socket(_socket: &Path) -> bool {
    false
}

/// Refuse to let a development build touch the day-to-day server.
///
/// Every local connection and every server bind passes through this. A
/// [`instance::BuildKind::Dev`] process aimed at the production socket, by
/// `--socket`, `PHUX_SOCKET`, `PHUX_PROFILE=default`, or a symlink, gets an
/// error naming the dev server to use instead. There is no override.
///
/// # Errors
///
/// The refusal, as a message for the caller to surface: the failure on
/// its first line, then one `hint: ` line per remedy ([`guard::split_hints`]).
pub fn refuse_dev_on_production(socket: &Path) -> Result<(), String> {
    if instance::build_kind() != instance::BuildKind::Dev {
        return Ok(());
    }
    if is_login_runtime_socket(&guard::resolve(socket)) {
        return Err(refusal(socket));
    }
    for production in production_socket_candidates() {
        refuse_if_same_socket(socket, &production)?;
    }
    Ok(())
}

fn refuse_if_same_socket(socket: &Path, production: &Path) -> Result<(), String> {
    if guard::same_path(socket, production) {
        return Err(refusal(production));
    }
    Ok(())
}

/// The refusal: a short failure line, then one `hint: ` line per remedy
/// ([`guard::HINT_PREFIX`]).
fn refusal(production: &Path) -> String {
    format!(
        "refusing to use the production phux socket {} from a development build\n\
         hint: dev builds run their own server under the `{}` profile\n\
         hint: use `phux` from the installed release for the production server, and \
         never copy a dev build over the installed binary",
        production.display(),
        instance::DEV_PROFILE,
    )
}

/// The advisory lock serialising server auto-spawn within one profile.
///
/// A sibling of the socket rather than the socket itself: the socket is
/// unlinked and recreated across server generations, and a lock whose inode
/// changes underneath its holders is not a lock.
#[must_use]
pub fn spawn_lock_path(socket: &Path) -> PathBuf {
    let lock_name = match socket.file_name() {
        Some(name) if name != LINE_ONE_SOCKET => {
            let mut lock_name = name.to_os_string();
            lock_name.push(".spawn.lock");
            lock_name
        }
        _ => OsString::from("spawn.lock"),
    };
    socket
        .parent()
        .map_or_else(|| PathBuf::from("/tmp"), Path::to_path_buf)
        .join(lock_name)
}

/// The lock a server holds (`flock`, exclusive) while it serves `socket`.
///
/// One server per socket path. Never unlinked, so every holder locks the
/// same inode. A held lock means a live server even when its socket refuses
/// a connect (a full listen backlog refuses like a dead one).
#[must_use]
pub fn server_lock_path(socket: &Path) -> PathBuf {
    let mut path = socket.as_os_str().to_owned();
    path.push(".lock");
    path.into()
}

/// Whether a server currently holds `socket`'s [`server_lock_path`].
/// Missing or unreadable lock files hold nothing.
fn server_lock_held(socket: &Path) -> bool {
    let Ok(file) = std::fs::File::open(server_lock_path(socket)) else {
        return false;
    };
    matches!(
        file.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    )
}

/// What a probe of a socket path found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocketState {
    /// Nothing at the path. A server may be spawned.
    Absent,
    /// A socket file exists but nothing accepts on it: the server it belonged
    /// to died without unlinking (SIGKILL, panic, power loss, a supervisor
    /// tearing it down). The entry must be removed before a new server can
    /// bind, and — critically — a client must treat this as "no server" and
    /// auto-spawn rather than reporting a dead socket to the user.
    Stale,
    /// Something accepted a connection. A server is live; do not touch it.
    Live,
}

impl SocketState {
    /// Whether a server should be started for this state.
    #[must_use]
    pub const fn needs_server(self) -> bool {
        matches!(self, Self::Absent | Self::Stale)
    }
}

/// Classify `path` by attempting a connection.
///
/// Existence is not liveness: a socket file outlives the process that bound
/// it, so gating auto-spawn on `Path::exists` would wedge every invocation
/// after a server dies uncleanly.
///
/// A connect to an unbound Unix socket fails immediately with
/// `ECONNREFUSED`, so no timeout is imposed. Errors other than "refused" or
/// "not found" (notably `EPERM` on another user's socket) classify as
/// [`SocketState::Live`]: a false `Stale` unlinks a healthy server's socket,
/// a false `Live` is only a clear error message.
#[must_use]
#[cfg(unix)]
pub fn probe(path: &Path) -> SocketState {
    if !path.exists() {
        return SocketState::Absent;
    }
    match UnixStream::connect(path) {
        Ok(stream) => {
            // Drop immediately: this is a liveness probe, not a session. The
            // server sees a connect-then-disconnect with no HELLO and reaps
            // the peer without allocating one.
            drop(stream);
            SocketState::Live
        }
        // A refusal from a socket whose server still holds the lock is a
        // busy server, not a dead one.
        Err(err) if is_unbound(&err) && !server_lock_held(path) => SocketState::Stale,
        Err(_) => SocketState::Live,
    }
}

/// Whether a server at `path` accepts a connection right now.
///
/// Stricter than [`probe`]'s `Live`: a server that holds the lock but has
/// not bound yet (or is too busy to accept) is live, not accepting, so
/// waiting for a fresh server to come up uses this.
#[must_use]
#[cfg(unix)]
pub fn accepts(path: &Path) -> bool {
    UnixStream::connect(path).is_ok()
}

/// Without Unix sockets nothing here can accept.
#[must_use]
#[cfg(not(unix))]
pub const fn accepts(_path: &Path) -> bool {
    false
}

/// Without Unix-socket probing an existing entry is conservatively live,
/// never stale: callers must not unlink an unprobeable path.
#[must_use]
#[cfg(not(unix))]
pub fn probe(path: &Path) -> SocketState {
    if path.exists() {
        SocketState::Live
    } else {
        SocketState::Absent
    }
}

/// Whether a connect error means "no process is bound here".
#[cfg(unix)]
fn is_unbound(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
    )
}

/// Probes [`reap_stale`] needs, all `Stale`, before it unlinks.
const REAP_PROBE_ATTEMPTS: u32 = 4;

/// Pause between [`reap_stale`]'s probes.
const REAP_PROBE_RETRY: std::time::Duration = std::time::Duration::from_millis(100);

/// Remove a socket entry previously classified [`SocketState::Stale`].
///
/// Re-probes first. Between the original probe and this call a server may
/// have bound the path — the auto-spawn lock makes that unlikely but not
/// impossible, and unlinking a live server's socket is the exact failure this
/// module exists to prevent. A path that has become live is left alone and
/// reported as `Ok(false)`.
///
/// # Errors
/// Propagates the unlink failure, except `NotFound` — another party winning
/// the same cleanup is success, not an error.
pub fn reap_stale(path: &Path) -> io::Result<bool> {
    // Unlinking is the one irreversible step, so a refusal must repeat
    // before it counts: a server too old to hold the lock still refuses
    // while its backlog is full, and losing its socket strands its panes.
    for attempt in 0..REAP_PROBE_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(REAP_PROBE_RETRY);
        }
        if probe(path) != SocketState::Stale {
            return Ok(false);
        }
    }
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn production_socket_is_refused_through_a_symlinked_directory() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let production = real.join("phux.sock");

        let refusal = refuse_if_same_socket(&link.join("phux.sock"), &production)
            .expect_err("the same socket through a symlink is still production");
        assert!(refusal.contains("development build"), "{refusal}");
        assert!(refuse_if_same_socket(&real.join("other.sock"), &production).is_ok());
        assert!(refuse_if_same_socket(&dir.path().join("phux.sock"), &production).is_ok());
    }

    #[test]
    fn test_binaries_may_not_use_the_production_socket() {
        // Tests are dev builds, so the live guard applies to them too.
        for production in production_socket_candidates() {
            assert!(refuse_dev_on_production(&production).is_err());
        }
        for name in BOTH {
            let socket = Path::new("/run/user/1000/phux").join(name);
            assert!(refuse_dev_on_production(&socket).is_err(), "{name}");
            let known = production_socket_candidates();
            assert!(known.iter().any(|path| path.ends_with(name)), "{name}");
        }
        // A sandbox that pins the released layout under a temp runtime dir
        // is not production.
        let dir = tempfile::tempdir().unwrap();
        assert!(refuse_dev_on_production(&dir.path().join("run/phux/phux.sock")).is_ok());
    }

    #[test]
    fn dev_builds_skip_an_inherited_production_socket() {
        let production = production_socket_candidates().remove(0);
        let env = || Some(production.clone().into_os_string());
        assert_eq!(inherited_socket(env(), true), None);
        assert_eq!(inherited_socket(env(), false), Some(production.clone()));
        let custom = PathBuf::from("/tmp/custom/phux.sock");
        assert_eq!(
            inherited_socket(Some(custom.clone().into_os_string()), true),
            Some(custom)
        );
        assert_eq!(inherited_socket(None, true), None);
        assert_eq!(inherited_socket(Some(OsString::new()), false), None);
    }

    #[test]
    fn only_the_login_runtime_layout_matches() {
        for (path, login) in [
            ("/run/user/501/phux/phux.sock", true),
            ("/run/user/501/phux/phux2.sock", true),
            ("/run/user/501/phux/other.sock", false),
            ("/run/user/501/phux-dev/phux.sock", false),
            ("/run/user/x/phux/phux.sock", false),
            ("/tmp/run/user/501/phux/phux.sock", false),
        ] {
            assert_eq!(is_login_runtime_socket(Path::new(path)), login, "{path}");
        }
    }

    #[test]
    fn a_bound_socket_probes_live() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("phux.sock");
        let _listener = UnixListener::bind(&path).expect("bind");
        assert_eq!(probe(&path), SocketState::Live);
        assert!(!probe(&path).needs_server());
    }

    #[test]
    fn a_socket_whose_server_died_probes_stale() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("phux.sock");
        let listener = UnixListener::bind(&path).expect("bind");
        // Closing the listener without unlinking is exactly what a SIGKILLed
        // server leaves behind — the file remains, nothing accepts.
        drop(listener);
        assert!(path.exists(), "the socket file must outlive the listener");
        assert_eq!(probe(&path), SocketState::Stale);
        assert!(
            probe(&path).needs_server(),
            "a stale socket must not block auto-spawn — this is phux-zomb.1"
        );
    }

    /// A refusing socket whose server still holds the lock is a busy live
    /// server (macOS refuses a full backlog like a dead socket): it probes
    /// live and is never reaped. Released, the same entry is stale.
    #[test]
    fn a_held_server_lock_keeps_a_refusing_socket_live() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("phux.sock");
        drop(UnixListener::bind(&path).expect("bind"));
        let lock = std::fs::File::create(server_lock_path(&path)).expect("lock file");
        lock.lock().expect("hold the server lock");

        assert_eq!(probe(&path), SocketState::Live);
        assert!(
            !reap_stale(&path).expect("reap"),
            "a held lock is not reaped"
        );
        assert!(path.exists());

        lock.unlock().expect("release");
        assert_eq!(probe(&path), SocketState::Stale);
    }

    #[test]
    fn reaping_removes_a_stale_entry_and_unblocks_bind() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("phux.sock");
        drop(UnixListener::bind(&path).expect("bind"));
        assert!(reap_stale(&path).expect("reap"), "stale entry is removed");
        assert_eq!(probe(&path), SocketState::Absent);
        // The whole point: a fresh server can now bind.
        UnixListener::bind(&path).expect("rebind after reap");
    }

    #[test]
    fn reaping_refuses_to_unlink_a_live_socket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("phux.sock");
        let _listener = UnixListener::bind(&path).expect("bind");
        assert!(
            !reap_stale(&path).expect("reap"),
            "live socket is untouched"
        );
        assert!(path.exists(), "a live server keeps its socket");
    }

    #[test]
    fn reaping_a_missing_path_is_not_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!reap_stale(&dir.path().join("nope.sock")).expect("reap"));
    }

    #[test]
    fn the_spawn_lock_is_a_sibling_of_the_socket() {
        let socket = default_socket_path();
        let lock = spawn_lock_path(&socket);
        assert_eq!(lock.parent(), socket.parent());
        assert_ne!(lock, socket, "the lock must not be the socket itself");
        assert_eq!(lock.file_name().unwrap(), "spawn.lock");
    }

    #[test]
    fn custom_sockets_have_distinct_spawn_locks() {
        let first = Path::new("/tmp/phux/first.sock");
        let second = Path::new("/tmp/phux/second.sock");

        assert_ne!(spawn_lock_path(first), spawn_lock_path(second));
        assert_eq!(
            spawn_lock_path(first),
            Path::new("/tmp/phux/first.sock.spawn.lock")
        );
    }
}

#[cfg(test)]
#[cfg(not(unix))]
mod portable_tests {
    use super::*;

    #[test]
    fn unprobeable_entries_are_never_reaped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("not-a-native-socket");
        std::fs::write(&path, "do not remove").expect("fixture");
        assert_eq!(probe(&path), SocketState::Live);
        assert!(!reap_stale(&path).expect("conservative reap"));
        assert!(path.exists());
        assert_eq!(probe(&dir.path().join("absent")), SocketState::Absent);
    }

    #[test]
    fn linux_paths_are_not_native_production_sockets() {
        assert!(refuse_dev_on_production(Path::new("/run/user/1000/phux/phux.sock")).is_ok());
    }
}
