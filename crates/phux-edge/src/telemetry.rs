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
//! the server runs.

use std::path::{Path, PathBuf};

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

mod crash;
pub use crash::install_server_panic_hook;
mod rotation;
use rotation::rotate_server_log_if_needed;
pub use rotation::run_log_rotation_task;

/// Roll `path` aside at or above `threshold`, keeping up to `max_generations`
/// generations.
///
/// Copy the live file to `.1` and let the caller harden the copy
/// before truncating the live file in place. Truncating keeps existing writers
/// and `tail -f` readers on the same inode. Returns whether it rotated.
pub fn rotate_log(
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
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)?;
        // Tighten a pre-existing looser file. A device has the mode that all of
        // this computer need.
        if file.metadata()?.is_file() {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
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
    install(level, named_log())
}

/// As [`init`], for a process that has to end with another one: a pipe that
/// nobody reads is no log, as it would wait for a reader for ever.
///
/// # Errors
///
/// A subscriber is already installed, or the log file cannot be opened.
pub fn init_at_once() -> Result<Option<WorkerGuard>, Box<dyn std::error::Error + Send + Sync>> {
    install(None, named_log().filter(|path| !waits_for_a_reader(path)))
}

fn named_log() -> Option<PathBuf> {
    let path = std::env::var_os(ENV_LOG_PATH).filter(|path| !path.is_empty());
    path.map(PathBuf::from)
}

/// Whether to open it for writing would wait.
fn waits_for_a_reader(path: &Path) -> bool {
    use std::os::unix::fs::{FileTypeExt as _, OpenOptionsExt as _};
    let is_pipe = std::fs::metadata(path).is_ok_and(|is| is.file_type().is_fifo());
    let mut tries = std::fs::OpenOptions::new();
    tries.write(true).custom_flags(nix::libc::O_NONBLOCK);
    is_pipe && tries.open(path).is_err()
}

fn install(
    level: Option<tracing::level_filters::LevelFilter>,
    log: Option<PathBuf>,
) -> Result<Option<WorkerGuard>, Box<dyn std::error::Error + Send + Sync>> {
    let format = LogFormat::from_env();

    // Always-on stderr layer, ANSI only for an operator. An
    // auto-spawned or supervised server's stderr is the server log file.
    let ansi = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let stderr_layer = fmt_layer(format, std::io::stderr as fn() -> std::io::Stderr, ansi);

    // Optional file tee, without ANSI codes.
    let (file_layer, guard) = match log {
        Some(path) => {
            let (writer, guard) = file_writer(&path)?;
            (Some(fmt_layer(format, writer, false)), Some(guard))
        }
        None => (None, None),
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

#[cfg(test)]
mod tests {
    use super::rotation::LOG_ROTATE_THRESHOLD_BYTES;
    use super::*;
    use crate::test_support::with_env;

    #[test]
    fn only_a_pipe_that_nobody_reads_is_waited_for() -> Result<(), Box<dyn std::error::Error>> {
        use rustix::fs::{Mode, OFlags};
        let dir = tempfile::tempdir()?;
        let (pipe, file) = (dir.path().join("pipe"), dir.path().join("file"));
        nix::unistd::mkfifo(&pipe, nix::sys::stat::Mode::S_IRWXU)?;
        assert!(!waits_for_a_reader(&file));
        std::fs::write(&file, "")?;
        assert!(!waits_for_a_reader(&file));
        assert!(waits_for_a_reader(&pipe));
        let _reads = rustix::fs::open(&pipe, OFlags::RDONLY | OFlags::NONBLOCK, Mode::empty())?;
        assert!(!waits_for_a_reader(&pipe));
        Ok(())
    }

    pub(super) fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    }

    pub(super) fn read(path: &Path) -> String {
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

    /// As root, `/dev/null` would be closed to everybody else.
    #[test]
    fn what_is_no_file_keeps_its_mode() -> Result<(), Box<dyn std::error::Error>> {
        harden_log_sink(Path::new("/dev/null"))?;
        assert_eq!(mode(Path::new("/dev/null")), 0o666);
        Ok(())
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
