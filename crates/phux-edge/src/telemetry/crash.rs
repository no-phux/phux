//! What a server's panic leaves in its log.

use std::path::PathBuf;

use super::ENV_LOG_PATH;

/// Whether the server panic hook is installed (re-install would chain).
static SERVER_PANIC_HOOK_INSTALLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Install a panic hook that logs the message and backtrace through `tracing`
/// (and synchronously to `PHUX_LOG`), then chains the previous hook.
///
/// Idempotent. For long-running daemons only, after [`super::init`]. The backtrace is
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
    use super::super::tests::{mode, read};
    use super::*;
    use crate::test_support::with_env;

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

            let dir = crate::test_support::private_tempdir();
            let path = dir.path().join("crash.log");
            with_env(ENV_LOG_PATH, Some(path.as_os_str()), || {
                install_server_panic_hook();
                assert!(std::panic::catch_unwind(breaks_here).is_err());
            });
            let record = read(&path);
            assert!(record.contains("backtrace=   0:"), "{record}");
            // CI takes the names out of its test binaries.
            let here = std::backtrace::Backtrace::force_capture().to_string();
            if here.contains("a_panic_records") {
                assert!(record.contains("breaks_here"), "{record}");
            }
        })
    }
}
