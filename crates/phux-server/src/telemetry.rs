//! Process-global `tracing` setup.
//!
//! * [`init`]: server and one-shot CLI. Logs to stderr (stdout carries
//!   protocol/PTY bytes), plus a non-blocking tee to `PHUX_LOG` when set.
//!   The returned [`WorkerGuard`] must live for the process.
//! * [`init_client`]: TUI. Never stderr (the alt screen owns it); a file
//!   only on request (`PHUX_LOG` or `RUST_LOG`), written synchronously
//!   (`std::process::exit` would lose a buffered tail).
//!
//! `RUST_LOG` filters (default `phux=info,quictun=info,warn`); `PHUX_LOG_FORMAT` picks
//! `text` or `json`. Both layers report span-close timing. Call either at
//! most once per process. The canonical server log is also rotated while
//! the server runs ([`run_log_rotation_task`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use phux_config::instance::server_log_path;
use phux_plugin::startup_log::generation_path;
/// Re-exported so binaries can hold it without depending on
/// `tracing-appender`; dropping it stops the non-blocking writer.
pub use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::Layer;
use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{EnvFilter, fmt};

mod client;
pub use client::init_client;

/// Default filter, `RUST_LOG` unset; stderr has no dialing. `quictun` is
/// the relay `phux relay run` serves: its tunnels and bridged consumers are
/// the relay's whole story.
const STDERR_FILTER: &str = "phux=info,quictun=info,phux_client_runtime=warn,warn";

/// Explicit log file path: a server tee, or the client's file instead of
/// the per-pid default.
const ENV_LOG_PATH: &str = "PHUX_LOG";

/// Log format: `text` (default) or `json`.
const ENV_LOG_FORMAT: &str = "PHUX_LOG_FORMAT";

// Like the tracing subscriber, this switch belongs to the server process.
// Existing pumps see reloads without watching or reading the config file.
static RESYNC_LOGS: AtomicBool = AtomicBool::new(false);

/// Apply the server's routine backpressure logging choice at start and reload.
pub fn configure_resync_logs(config: &phux_config::Config) {
    let enabled = config.labs.enabled(phux_config::labs::RESYNC_LOGS);
    if RESYNC_LOGS.swap(enabled, Ordering::Relaxed) != enabled {
        tracing::info!(enabled, "terminal resync logging changed");
    }
}

pub(crate) fn resync_logs_enabled() -> bool {
    RESYNC_LOGS.load(Ordering::Relaxed)
}

/// Output encoding for a fmt layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogFormat {
    /// Human-readable single-line text (the historical default).
    Text,
    /// One JSON object per line — `jq`/`grep`-able structured logs.
    Json,
}

impl LogFormat {
    /// From `PHUX_LOG_FORMAT`; anything unrecognized is text, so a typo never
    /// stops logging.
    fn from_env() -> Self {
        match std::env::var(ENV_LOG_FORMAT) {
            Ok(v) if v.eq_ignore_ascii_case("json") => Self::Json,
            _ => Self::Text,
        }
    }
}

/// Build the env filter from `RUST_LOG`, falling back to the supplied default.
fn env_filter(default: &str) -> EnvFilter {
    EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default))
}

/// A fmt layer over `writer` in `format`, with span-close timing.
fn fmt_layer<S, W>(format: LogFormat, writer: W, ansi: bool) -> Box<dyn Layer<S> + Send + Sync>
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> fmt::MakeWriter<'w> + Send + Sync + 'static,
{
    match format {
        LogFormat::Text => fmt::layer()
            .with_writer(writer)
            .with_ansi(ansi)
            .with_span_events(FmtSpan::CLOSE)
            .boxed(),
        LogFormat::Json => fmt::layer()
            .json()
            .with_writer(writer)
            .with_span_events(FmtSpan::CLOSE)
            .boxed(),
    }
}

mod rotation;
use rotation::rotate_server_log_if_needed;
pub use rotation::run_log_rotation_task;

/// Roll `path` aside at or above `threshold`, keeping up to `max_generations`
/// generations. Copy the live file to `.1` and let the caller harden the copy
/// before truncating the live file in place. Truncating keeps existing writers
/// and `tail -f` readers on the same inode. Returns whether it rotated.
pub(crate) fn rotate_log(
    path: &Path,
    threshold: u64,
    max_generations: usize,
    harden_copy: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<bool> {
    let Ok(meta) = std::fs::metadata(path) else {
        return Ok(false);
    };
    if meta.len() < threshold {
        return Ok(false);
    }
    // Shift highest first, overwriting the oldest generation.
    for n in (1..max_generations).rev() {
        let from = generation_path(path, n);
        if from.exists() {
            std::fs::rename(from, generation_path(path, n + 1))?;
        }
    }
    if max_generations > 0 {
        let gen1 = generation_path(path, 1);
        std::fs::copy(path, &gen1)?;
        harden_copy(&gen1)?;
    }
    std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)?;
    Ok(true)
}

/// A non-blocking appender at `path` (parent made), plus its
/// [`WorkerGuard`]. Rotates at open.
fn file_writer(
    path: &Path,
) -> std::io::Result<(tracing_appender::non_blocking::NonBlocking, WorkerGuard)> {
    if let Some(parent) = path.parent() {
        crate::owner_dir::create(parent)?;
    }
    let _ = rotate_server_log_if_needed(path);
    Ok(tracing_appender::non_blocking(appender(path)?))
}

/// An owner-only (ADR-0028) appender to exactly `path`, parent created.
fn appender(path: &Path) -> std::io::Result<tracing_appender::rolling::RollingFileAppender> {
    if let Some(parent) = path.parent() {
        crate::owner_dir::create(parent)?;
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let file_name = path.file_name().ok_or_else(|| {
        std::io::Error::other(format!(
            "PHUX_LOG path has no file name: {}",
            path.display()
        ))
    })?;
    // Pre-create owner-only; the appender's default is 0o644.
    harden_log_sink(path)?;
    Ok(tracing_appender::rolling::never(
        dir.map_or_else(|| PathBuf::from("."), Path::to_path_buf),
        file_name,
    ))
}

/// Ensure the sink exists with mode `0o600` before any write (ADR-0028):
/// logs carry sensitive operational detail. No-op off Unix.
fn harden_log_sink(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        // Create at 0o600 atomically, never briefly readable.
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)?;
        // Tighten a pre-existing looser file.
        let perms = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(path, perms)?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Per-pid client log path, `<state dir>/client-<pid>.log`.
#[must_use]
pub fn default_client_log_path() -> PathBuf {
    let mut dir = state_dir();
    dir.push(format!("client-{}.log", std::process::id()));
    dir
}

/// phux's per-user, per-profile state directory
/// (`$XDG_STATE_HOME/phux`, else `~/.local/state/phux`), holding logs and
/// provisioned credentials; profile-scoped via
/// [`phux_config::instance::state_dir`].
#[must_use]
pub fn state_dir() -> PathBuf {
    phux_config::instance::state_dir()
}

/// Install the subscriber for a server or one-shot CLI process, before the
/// runtime is built.
///
/// Logs to stderr, and to `PHUX_LOG` when set (hold the
/// returned [`WorkerGuard`]). Installs no panic hook: daemons call
/// [`install_server_panic_hook`] themselves.
///
/// # Errors
///
/// A subscriber is already installed, or the log file cannot be opened.
pub fn init() -> Result<Option<WorkerGuard>, Box<dyn std::error::Error + Send + Sync>> {
    init_with_level(None)
}

/// Install the same subscriber as [`init`], using a supplied level in place of `RUST_LOG`.
///
/// # Errors
/// A subscriber is already installed, or the log file cannot be opened.
pub fn init_with_level(
    level: Option<tracing::level_filters::LevelFilter>,
) -> Result<Option<WorkerGuard>, Box<dyn std::error::Error + Send + Sync>> {
    let format = LogFormat::from_env();

    // Always-on stderr layer, ANSI only for an operator. An
    // auto-spawned or supervised server's stderr is the server log file.
    let ansi = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let stderr_layer = fmt_layer(format, std::io::stderr as fn() -> std::io::Stderr, ansi);

    // Optional file tee, without ANSI codes.
    let (file_layer, guard) = match std::env::var_os(ENV_LOG_PATH) {
        Some(path) if !path.is_empty() => {
            let path = PathBuf::from(path);
            let (writer, guard) = file_writer(&path)?;
            (Some(fmt_layer(format, writer, false)), Some(guard))
        }
        _ => (None, None),
    };

    tracing_subscriber::registry()
        .with(level.map_or_else(
            || env_filter(STDERR_FILTER),
            |level| EnvFilter::new(level.to_string()),
        ))
        .with(stderr_layer)
        .with(file_layer)
        .try_init()?;

    Ok(guard)
}

/// Whether the server panic hook is installed (re-install would chain).
static SERVER_PANIC_HOOK_INSTALLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Install a panic hook that logs the message and backtrace through `tracing`
/// (and synchronously to `PHUX_LOG`), then chains the previous hook.
///
/// Idempotent. For long-running daemons only, after [`init`]. The backtrace is
/// taken whatever `RUST_BACKTRACE` says: nobody sets it before a crash.
pub fn install_server_panic_hook() {
    use std::sync::atomic::Ordering;
    if SERVER_PANIC_HOOK_INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        let location = info
            .location()
            .map_or_else(|| "<unknown>".to_owned(), ToString::to_string);
        tracing::error!(
            panic.location = %location,
            panic.message = %info,
            panic.backtrace = %backtrace,
            "server panic",
        );
        // Under `panic = "abort"` the queued event is never flushed; write it
        // synchronously too.
        append_panic_record_synchronously(&location, &info.to_string(), &backtrace);
        previous(info);
    }));
}

/// Append a panic record straight to `PHUX_LOG`, bypassing the non-blocking
/// appender whose guard never flushes under `panic = "abort"`. A duplicate
/// under unwind beats silence. Every failure is swallowed: a panic here
/// would abort with no record.
fn append_panic_record_synchronously(
    location: &str,
    message: &str,
    backtrace: &std::backtrace::Backtrace,
) {
    let Some(path) = std::env::var_os(ENV_LOG_PATH).filter(|value| !value.is_empty()) else {
        return;
    };
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // 0o600, like `harden_log_sink` (ADR-0028).
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(PathBuf::from(path)) {
        use std::io::Write as _;
        let _ = writeln!(
            file,
            "server panic (synchronous crash record) location={location} message={message} backtrace={backtrace}"
        );
        let _ = file.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::rotation::LOG_ROTATE_THRESHOLD_BYTES;
    use super::*;

    /// Run `f` with `key` set (or removed), then restore it, holding the
    /// shared lib-test environment lock throughout.
    fn with_env<R>(key: &str, value: Option<&std::ffi::OsStr>, f: impl FnOnce() -> R) -> R {
        let _lock = crate::test_support::env_lock();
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

    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).expect("read")
    }

    #[test]
    fn log_format_from_env_parses_json_case_insensitively() {
        for (value, format) in [
            (Some("JSON"), LogFormat::Json),
            (Some("text"), LogFormat::Text),
            (None, LogFormat::Text),
        ] {
            let value = value.map(std::ffi::OsStr::new);
            assert_eq!(with_env(ENV_LOG_FORMAT, value, LogFormat::from_env), format);
        }
    }

    #[test]
    fn log_paths_honor_xdg_state_home_and_scope_the_client_by_pid() -> std::io::Result<()> {
        crate::test_support::with_private_state(
            log_paths_honor_xdg_state_home_and_scope_the_client_by_pid,
            check_log_paths,
        )
    }

    fn check_log_paths() {
        let home = PathBuf::from(std::env::var_os("XDG_STATE_HOME").unwrap());
        let dir = state_dir();
        assert_eq!(
            server_log_path(),
            home.join(dir.file_name().unwrap()).join("server.log")
        );
        let client = default_client_log_path();
        let name = format!("client-{}.log", std::process::id());
        assert_eq!(client, state_dir().join(name));
    }

    #[test]
    fn empty_state_home_uses_the_default_log_directory() -> std::io::Result<()> {
        crate::test_support::with_state_home(
            empty_state_home_uses_the_default_log_directory,
            "".as_ref(),
            || {
                let dir = state_dir();
                let expected = PathBuf::from(".local/state").join(dir.file_name().unwrap());
                assert!(server_log_path().ends_with(expected.join("server.log")));
                Ok(())
            },
        )
    }

    /// The synchronous crash record lands without a guard, at 0o600, and
    /// only when `PHUX_LOG` names a sink.
    #[test]
    fn panic_record_is_written_synchronously_at_owner_only_mode() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("panic-sync.log");
        let record = || {
            append_panic_record_synchronously(
                "src/thing.rs:42:7",
                "panicked at 'kaboom'",
                &std::backtrace::Backtrace::disabled(),
            );
        };
        with_env(ENV_LOG_PATH, None, record);
        assert!(!path.exists());
        with_env(ENV_LOG_PATH, Some(path.as_os_str()), record);
        let contents = read(&path);
        assert!(contents.contains("src/thing.rs:42:7") && contents.contains("kaboom"));
        assert_eq!(mode(&path), 0o600);
    }

    /// Nobody has set `RUST_BACKTRACE` when it happens.
    #[test]
    fn a_panic_records_the_names_of_functions() -> std::io::Result<()> {
        crate::test_support::with_private_state(a_panic_records_the_names_of_functions, || {
            #[inline(never)]
            fn breaks_here() {
                panic!("forced");
            }

            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("crash.log");
            with_env(ENV_LOG_PATH, Some(path.as_os_str()), || {
                install_server_panic_hook();
                std::panic::catch_unwind(breaks_here).expect_err("it breaks");
            });
            let record = read(&path);
            assert!(record.contains("breaks_here"), "{record}");
        })
    }

    /// The writer creates parent and file at 0o600 (re-tightening a looser
    /// one) and flushes on guard drop.
    #[test]
    fn file_writer_creates_an_owner_only_sink_and_flushes_on_drop() {
        use std::io::Write as _;
        use std::os::unix::fs::PermissionsExt as _;
        use tracing_subscriber::fmt::MakeWriter as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("phux-test.log");
        {
            let (writer, _guard) = file_writer(&path).expect("file writer");
            assert_eq!(mode(&path), 0o600);
            writeln!(writer.make_writer(), "{{\"hello\":\"world\"}}").expect("write");
        }
        let line = read(&path);
        let parsed: serde_json::Value = serde_json::from_str(line.trim()).expect("JSON line");
        assert_eq!(parsed["hello"], "world");

        let loose = dir.path().join("loose.log");
        std::fs::write(&loose, b"old line\n").expect("seed file");
        std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let _writer = file_writer(&loose).expect("file writer");
        assert_eq!(mode(&loose), 0o600);
    }

    /// Below the threshold nothing moves; above it `.1` gets the content at
    /// 0o600 and the live file keeps its mode and inode for `tail -f`.
    #[test]
    fn rotate_log_copies_to_generation_one_and_truncates_in_place() {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.log");
        std::fs::write(&path, b"pre-rotation\n").expect("seed");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        assert!(!rotate_log(&path, 1024, 4, harden_log_sink).expect("rotate check"));
        assert!(!generation_path(&path, 1).exists());
        assert_eq!(read(&path), "pre-rotation\n");

        let reader = std::fs::File::open(&path).expect("open before rotation");
        let inode = reader.metadata().expect("metadata").ino();
        assert!(rotate_log(&path, 4, 4, harden_log_sink).expect("rotate"));
        assert_eq!(std::fs::metadata(&path).expect("metadata").ino(), inode);
        assert_eq!(read(&path), "");
        assert_eq!(read(&generation_path(&path, 1)), "pre-rotation\n");
        assert_eq!(mode(&path), 0o644);
        assert_eq!(mode(&generation_path(&path, 1)), 0o600);
    }

    #[test]
    fn rotate_log_caps_retained_generations_dropping_the_oldest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.log");
        let (gen1, gen2) = (generation_path(&path, 1), generation_path(&path, 2));
        std::fs::write(&path, b"live\n").expect("seed live");
        std::fs::write(&gen1, b"one\n").expect("seed .1");
        std::fs::write(&gen2, b"two\n").expect("seed .2");

        assert!(rotate_log(&path, 1, 2, harden_log_sink).expect("rotate"));
        assert_eq!(
            (read(&gen1), read(&gen2)),
            ("live\n".into(), "one\n".into())
        );
        assert!(!generation_path(&path, 3).exists());
    }

    /// The periodic check rotates an oversized log with production limits.
    /// The path is passed in, not set through `XDG_STATE_HOME`, so a raw
    /// `cargo test` running env-reading tests alongside stays race-free.
    #[test]
    fn rotate_server_log_if_needed_rotates_an_oversized_log() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("server.log");
        let oversized = usize::try_from(LOG_ROTATE_THRESHOLD_BYTES + 1).expect("fits");
        std::fs::write(&path, vec![b'x'; oversized]).expect("seed");
        assert!(rotate_server_log_if_needed(&path).expect("rotation check"));
        assert!(generation_path(&path, 1).exists());
        assert_eq!(read(&path), "");
    }
}
