//! Explicit native composition used only by host unit fixtures.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_panics_doc,
    clippy::must_use_candidate,
    unsafe_code,
    reason = "tests only"
)]

use std::path::Path;

use crate::workload::{ClientMaterial, EnrolledFor, RegisteredCredential, prepare_enrollment};

/// `phux_server_testkit::skip`, which a unit test cannot reach: let `by` go by
/// at once for everything that waits on tokio's clock.
#[cfg(test)]
pub async fn skip(by: std::time::Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

/// A fresh owner-only (0700) temporary directory.
pub fn private_tempdir() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt as _;

    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

/// A base for owned configured-share fixtures, outside Darwin's refused /private tree.
#[cfg(test)]
pub fn share_test_dir() -> std::path::PathBuf {
    if cfg!(target_os = "macos") {
        std::env::home_dir().expect("home for share test fixture")
    } else {
        std::env::temp_dir()
    }
}

/// Own a private child at a base accepted by configured-share root policy.
#[cfg(test)]
pub fn share_test_scratch() -> tempfile::TempDir {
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
pub fn peer(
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
pub fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Run the fixture in a fresh libtest process so workers inherit its state
/// directory and unrelated tests never see it. Only the child runs `body`.
pub fn with_private_state(
    test: impl Fn() -> std::io::Result<()>,
    body: impl FnOnce(),
) -> std::io::Result<()> {
    let home = private_tempdir();
    with_state_home(test, home.path(), || {
        body();
        Ok(())
    })
}

/// Run `body` in a process of its own, whose records are in `home`.
pub fn with_state_home(
    test: impl Fn() -> std::io::Result<()>,
    home: &Path,
    body: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<()> {
    const CHILD: &str = "PHUX_TEST_PRIVATE_STATE";
    let name = std::any::type_name_of_val(&test)
        .split_once("::")
        .expect("test function has a crate name")
        .1;
    if std::env::var(CHILD).as_deref() == Ok(name) {
        return body();
    }
    let output = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, name)
        .env("XDG_STATE_HOME", home)
        .output()?;
    // A stale filter also exits successfully with zero tests.
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{name}: {stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[test]
fn state_home_is_private_to_the_fixture_process_and_its_workers() -> std::io::Result<()> {
    fn write_worker_pid() -> std::io::Result<()> {
        let home = std::env::var_os("XDG_STATE_HOME")
            .ok_or_else(|| std::io::Error::other("worker did not inherit XDG_STATE_HOME"))?;
        let pid = std::path::PathBuf::from(home).join("worker.pid");
        std::fs::write(pid, std::process::id().to_string())
    }

    let original = std::env::var_os("XDG_STATE_HOME");
    let home = private_tempdir();
    with_state_home(
        state_home_is_private_to_the_fixture_process_and_its_workers,
        home.path(),
        || {
            std::thread::spawn(write_worker_pid)
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        },
    )?;
    assert_eq!(std::env::var_os("XDG_STATE_HOME"), original);
    if std::env::var_os("PHUX_TEST_PRIVATE_STATE").is_none() {
        let worker = std::fs::read_to_string(home.path().join("worker.pid"))?;
        assert_ne!(worker, std::process::id().to_string());
    }
    Ok(())
}

/// A generation-1 credential `id`, its own principal, holding `scopes`.
pub fn credential(id: &str, scopes: &[&str]) -> crate::auth::AuthenticatedCredential {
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
pub const TEST_TOKEN: [u8; crate::auth::TOKEN_LEN] = [0x11; crate::auth::TOKEN_LEN];

/// A store holding only [`TEST_TOKEN`], in `tokens` of a folder of its own: the
/// temporary folder itself can belong to root, and then no credential is read
/// from it.
pub fn token_store() -> (
    tempfile::TempDir,
    std::sync::Arc<crate::auth::ReloadingTokenStore>,
) {
    let dir = tempfile::tempdir().unwrap();
    let tokens = dir.path().join("tokens");
    crate::auth::write_test_credential(&tokens, &TEST_TOKEN);
    let store = crate::auth::ReloadingTokenStore::load(tokens).unwrap();
    (dir, std::sync::Arc::new(store))
}

/// `case` on a fresh current-thread runtime's `LocalSet`, as the server runs.
pub fn block_on_local<T>(case: impl std::future::Future<Output = T>) -> T {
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
pub fn scoped_dispatch(
    subscriber: impl tracing::Subscriber + Send + Sync + 'static,
) -> tracing::Dispatch {
    static ANCHOR: std::sync::LazyLock<tracing::Dispatch> = std::sync::LazyLock::new(|| {
        tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default())
    });
    std::sync::LazyLock::force(&ANCHOR);
    tracing::Dispatch::new(subscriber)
}

#[cfg(test)]
#[derive(Clone, Default)]
struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

#[cfg(test)]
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

/// Write a store at `path` where `secret` is the owner's.
pub fn write_test_credential(path: &Path, secret: &[u8; crate::auth::TOKEN_LEN]) {
    crate::auth::write_owner_credential(path, secret).unwrap();
}

/// Route this thread's audit records to a log in `dir`.
pub fn capture_for_test(dir: &Path, rotate_at: u64) {
    capture_for_test_with_reads(dir, rotate_at, crate::audit::AuditReads::Summary);
}

/// [`capture_for_test`], with `reads`.
pub fn capture_for_test_with_reads(dir: &Path, rotate_at: u64, reads: crate::audit::AuditReads) {
    let log = crate::audit::AuditLog::open_with_reads(dir, reads).expect("open test audit log");
    crate::audit::capture(log, rotate_at);
}

impl crate::workload::WorkloadPaths {
    /// Enroll `key` with those scopes, and put its chain at `chain_out` (tests only).
    pub fn enroll_test_scopes(
        &self,
        key: &rcgen::KeyPair,
        chain_out: &Path,
        scopes: &[&str],
        enrolled_for: Option<EnrolledFor>,
    ) -> RegisteredCredential {
        let scopes = scopes.iter().map(ToString::to_string).collect();
        let csr = rcgen::CertificateParams::new(vec!["client".to_owned()])
            .unwrap()
            .serialize_request(key)
            .unwrap();
        let material = ClientMaterial::from_pem(csr.pem().unwrap().as_bytes()).unwrap();
        let expires = jiff::Timestamp::now().as_second() + 3600;
        let prepared = prepare_enrollment(self, &material, expires).unwrap();
        std::fs::write(chain_out, prepared.issued_chain_pem().unwrap()).unwrap();
        prepared
            .commit_replacing(&self.registry, scopes, expires, None, enrolled_for)
            .unwrap()
    }
}

/// Run `f` with `key` set (or removed), then restore it, holding the
/// shared lib-test environment lock throughout.
#[cfg(test)]
pub(crate) fn with_env<R>(key: &str, value: Option<&std::ffi::OsStr>, f: impl FnOnce() -> R) -> R {
    let _lock = env_lock();
    let prev = std::env::var_os(key);
    // Both arms change the process-global environment. Every lib test
    // that does so holds `env_lock`, and every caller's `f` runs
    // synchronously on this thread and starts no threads.
    let set = |value: Option<&std::ffi::OsStr>| match value {
        // SAFETY: `env_lock` is held; see above.
        Some(v) => unsafe { std::env::set_var(key, v) },
        // SAFETY: `env_lock` is held; see above.
        None => unsafe { std::env::remove_var(key) },
    };
    set(value);
    let out = f();
    set(prev.as_deref());
    out
}

/// Parse a test's literal scopes.
pub fn parse_scopes(scopes: &[&str]) -> phux_protocol::scope::TerminalScopeSet {
    phux_protocol::scope::TerminalScopeSet::parse_all(scopes).expect("test scopes parse")
}
