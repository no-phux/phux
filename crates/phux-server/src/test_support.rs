//! Explicit native composition used only by host unit fixtures.

/// A fresh owner-only (0700) temporary directory.
#[cfg(test)]
pub(crate) fn private_tempdir() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt as _;

    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

/// A base for owned configured-share fixtures, outside Darwin's refused /private tree.
#[cfg(test)]
pub(crate) fn share_test_dir() -> std::path::PathBuf {
    if cfg!(target_os = "macos") {
        std::env::home_dir().expect("home for share test fixture")
    } else {
        std::env::temp_dir()
    }
}

/// Own a private child at a base accepted by configured-share root policy.
#[cfg(test)]
pub(crate) fn share_test_scratch() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt as _;

    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(share_test_dir())
        .unwrap()
}

#[test]
fn share_scratch_is_private_permitted_and_owned() {
    use std::os::unix::fs::PermissionsExt as _;

    let scratch = share_test_scratch();
    let path = scratch.path().to_path_buf();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
    assert!(phux_config::resolve_share_root(&path.display().to_string()).is_ok());
    scratch.close().unwrap();
    assert!(!path.exists());
}

/// A peer on `transport` running as the serving user.
pub(crate) fn peer(
    transport: phux_protocol::policy::TransportType,
) -> phux_protocol::policy::PeerIdentity {
    phux_protocol::policy::PeerIdentity {
        uid: nix::unistd::geteuid().as_raw(),
        pid: None,
        exe_path: None,
        mcp_host_key: None,
        transport,
        source_addr: None,
    }
}

/// Hold the lock every lib test that changes the process environment takes.
/// Plain `cargo test` runs tests as threads of one process.
#[cfg(test)]
pub(crate) fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Hold `$XDG_STATE_HOME` on `home` until drop. Share commands and the scan
/// both read [`crate::telemetry::state_dir`], so two tests must not change it
/// at once.
#[cfg(test)]
pub(crate) struct StateHome {
    prev: Option<std::ffi::OsString>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
pub(crate) fn hold_state_home(home: &std::path::Path) -> StateHome {
    let lock = env_lock();
    let prev = std::env::var_os("XDG_STATE_HOME");
    // SAFETY: `env_lock`, not test isolation, makes this sound: plain `cargo
    // test` runs these fixtures as threads of one process, and every lib test
    // that changes the environment holds that lock. std serializes its own
    // environment access, and the server reads this variable only through
    // `std::env`. Callers install the guard before starting workers and drop
    // it after they stop.
    unsafe { std::env::set_var("XDG_STATE_HOME", home) };
    StateHome { prev, _lock: lock }
}

#[cfg(test)]
impl Drop for StateHome {
    fn drop(&mut self) {
        // SAFETY: as in `hold_state_home`; this guard still holds the lock, and
        // callers have stopped their workers before dropping it.
        unsafe {
            match self.prev.take() {
                Some(value) => std::env::set_var("XDG_STATE_HOME", value),
                None => std::env::remove_var("XDG_STATE_HOME"),
            }
        }
    }
}

/// A generation-1 credential `id`, its own principal, holding `scopes`.
pub(crate) fn credential(id: &str, scopes: &[&str]) -> crate::auth::AuthenticatedCredential {
    crate::auth::AuthenticatedCredential {
        id: id.to_owned(),
        principal: id.to_owned(),
        scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
        issued_at: jiff::Timestamp::now(),
        expires_at: None,
        generation: 1,
        registry_instance: None,
        subject: None,
        managed: None,
    }
}

/// The one bearer secret transport fixtures know.
pub(crate) const TEST_TOKEN: [u8; crate::auth::TOKEN_LEN] = [0x11; crate::auth::TOKEN_LEN];

/// A token store file holding only [`TEST_TOKEN`].
pub(crate) fn token_store() -> (
    tempfile::NamedTempFile,
    std::sync::Arc<crate::auth::ReloadingTokenStore>,
) {
    let file = tempfile::NamedTempFile::new().unwrap();
    crate::auth::write_test_credential(file.path(), &TEST_TOKEN);
    let store = crate::auth::ReloadingTokenStore::load(file.path().to_path_buf()).unwrap();
    (file, std::sync::Arc::new(store))
}

/// `case` on a fresh current-thread runtime's `LocalSet`, as the server runs.
pub(crate) fn block_on_local<T>(case: impl std::future::Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    tokio::task::LocalSet::new().block_on(&runtime, case)
}

/// A dispatch for a test's scoped (`with_default`/`with_subscriber`) capture.
///
/// tracing-core caches each callsite's interest process-wide. While only one
/// dispatcher is registered it computes that interest from the default of
/// whichever thread first reaches the callsite, so a sibling test on another
/// thread can cache "never" under a live capture and silently drop its events.
/// A second, process-lifetime dispatcher keeps every rebuild consulting all
/// registered dispatchers.
pub(crate) fn scoped_dispatch(
    subscriber: impl tracing::Subscriber + Send + Sync + 'static,
) -> tracing::Dispatch {
    static ANCHOR: std::sync::LazyLock<tracing::Dispatch> = std::sync::LazyLock::new(|| {
        tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default())
    });
    std::sync::LazyLock::force(&ANCHOR);
    tracing::Dispatch::new(subscriber)
}

#[derive(Clone, Default)]
struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_scoped_capture_keeps_a_callsite_first_reached_on_another_thread() {
    fn probe() {
        tracing::info!(target: "phux_server::scoped_dispatch_probe", "probe");
    }

    let sink = Sink::default();
    let writer = sink.clone();
    let dispatch = scoped_dispatch(
        tracing_subscriber::fmt()
            .with_env_filter("off,phux_server::scoped_dispatch_probe=info")
            .with_writer(move || writer.clone())
            .finish(),
    );
    tracing::dispatcher::with_default(&dispatch, || {
        // A thread outside the capture reaches the callsite first.
        std::thread::spawn(probe).join().unwrap();
        probe();
    });
    assert!(!sink.0.lock().unwrap().is_empty());
}
