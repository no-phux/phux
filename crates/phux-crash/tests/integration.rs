//! Integration tests for phux-crash.
//!
//! These tests verify that installing the handler does not interfere with
//! tokio's own signal handling, that a
//! fatal signal still kills the process with that signal after the handler
//! runs, and that the terminal gets the restore bytes, only while armed.
//!
//! Tests that send fatal signals use subprocess isolation: the test process
//! re-executes itself with an env var that selects the crash scenario, so
//! the parent can verify outcomes without dying.

#![cfg(unix)]

use std::process::Command;

/// The current test binary as a subprocess with the given scenario.
fn scenario_command(scenario: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("current_exe"));
    command.env("CRASH_TEST_SCENARIO", scenario).args([
        "--ignored",
        "--exact",
        "--nocapture",
        "subprocess_entry",
    ]);
    command
}

/// Run the given scenario. Returns (exit status, stdout, stderr).
fn run_scenario(scenario: &str) -> (std::process::ExitStatus, String, String) {
    let output = scenario_command(scenario)
        .output()
        .expect("failed to spawn subprocess");
    (
        output.status,
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

// ── Subprocess entry point ──────────────────────────────────────────────

/// This test is `#[ignore]`d so it only runs when invoked as a subprocess
/// by the parent test via `run_scenario`. The `CRASH_TEST_SCENARIO` env
/// var selects which scenario to execute.
#[test]
#[ignore]
fn subprocess_entry() {
    let scenario = match std::env::var("CRASH_TEST_SCENARIO") {
        Ok(s) => s,
        Err(_) => return, // not a subprocess invocation
    };

    // Install the handler before anything else.
    phux_crash::install_terminal_restore_only();

    match scenario.as_str() {
        // Scenario 3: install handler, send ourselves SIGBUS.
        "sigbus" => {
            // SAFETY: raising a signal has no memory-safety preconditions.
            unsafe { libc::raise(libc::SIGBUS) };
        }

        // Scenario 4: install handler, send ourselves SIGSEGV.
        "sigsegv" => {
            // SAFETY: raising a signal has no memory-safety preconditions.
            unsafe { libc::raise(libc::SIGSEGV) };
        }

        // Scenario 4b (ADDED FOR PHUX): arm escape-code restoration the way
        // `RawModeGuard` does, then crash.
        "sigsegv_tui" => {
            phux_crash::enable_terminal_escape_restore();
            // SAFETY: raising a signal has no memory-safety preconditions.
            unsafe { libc::raise(libc::SIGSEGV) };
        }

        // Scenario 4c (ADDED FOR PHUX): arm and then DISARM escape
        // restoration, mirroring `RawModeGuard::drop`. A crash after the alt
        // screen is gone must not spray DECSETs across the normal screen.
        "sigsegv_after_disable" => {
            phux_crash::enable_terminal_escape_restore();
            phux_crash::disable_terminal_escape_restore();
            // SAFETY: raising a signal has no memory-safety preconditions.
            unsafe { libc::raise(libc::SIGSEGV) };
        }

        // Scenario 4d (ADDED FOR PHUX): asked to end while the TUI is up and
        // before, after, or although the client has its own say about it.
        "sigterm_tui" => {
            phux_crash::enable_terminal_escape_restore();
            // SAFETY: raising a signal has no memory-safety preconditions.
            unsafe { libc::raise(libc::SIGTERM) };
        }
        "sigterm_after_disable" => {
            phux_crash::enable_terminal_escape_restore();
            phux_crash::disable_terminal_escape_restore();
            // SAFETY: raising a signal has no memory-safety preconditions.
            unsafe { libc::raise(libc::SIGTERM) };
        }
        // Tokio's handler calls the one it replaced, which must let it be.
        "sigterm_handled" => {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(async {
                use tokio::signal::unix::{SignalKind, signal};
                phux_crash::enable_terminal_escape_restore();
                let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
                phux_crash::ending_signals_are_handled();
                // SAFETY: raising a signal has no memory-safety preconditions.
                unsafe { libc::raise(libc::SIGTERM) };
                tokio::time::timeout(std::time::Duration::from_secs(2), term.recv())
                    .await
                    .expect("SIGTERM should arrive within 2s");
            });
        }
        "sigterm_ignored" => {
            // SAFETY: neither call has memory-safety preconditions.
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_IGN);
                phux_crash::enable_terminal_escape_restore();
                libc::raise(libc::SIGTERM);
            }
        }

        // Scenario 6: install handler, abort. This is the path every Rust
        // panic takes in release builds (panic = "abort" → SIGABRT).
        "sigabrt" => {
            std::process::abort();
        }

        // Scenario 5: tokio runtime + signal coexistence, then clean shutdown.
        "tokio_signals" => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(async {
                use tokio::signal::unix::{SignalKind, signal};
                let mut usr1 = signal(SignalKind::user_defined1()).expect("SIGUSR1 handler");

                // Send ourselves SIGUSR1 and verify tokio receives it
                // (proves our SIGBUS/SIGSEGV handler doesn't clobber other signals).
                // SAFETY: raising a signal has no memory-safety preconditions.
                unsafe { libc::raise(libc::SIGUSR1) };
                tokio::time::timeout(std::time::Duration::from_secs(2), usr1.recv())
                    .await
                    .expect("SIGUSR1 should arrive within 2s");

                eprintln!("tokio_signals: SIGUSR1 received, signal coexistence OK");
            });
        }

        other => {
            eprintln!("unknown scenario: {other}");
            std::process::exit(99);
        }
    }
}

// ── Parent test cases ───────────────────────────────────────────────────

/// The handler leaves tokio's own signal handlers working.
#[test]
fn handler_does_not_clobber_other_signal_handlers() {
    let (status, _stdout, stderr) = run_scenario("tokio_signals");
    assert!(status.success(), "{status:?}\nstderr: {stderr}");
    assert!(stderr.contains("signal coexistence OK"), "stderr: {stderr}");
}

/// Each fatal signal kills the child with `SIG_DFL` restored and the signal
/// re-raised, not exited or swallowed; `panic = "abort"` builds die by SIGABRT.
#[test]
fn fatal_signals_are_reraised_with_default_disposition() {
    use std::os::unix::process::ExitStatusExt;

    for (scenario, expected) in [
        ("sigbus", libc::SIGBUS),
        ("sigsegv", libc::SIGSEGV),
        ("sigabrt", libc::SIGABRT),
    ] {
        let (status, _stdout, stderr) = run_scenario(scenario);
        assert_eq!(
            status.signal(),
            Some(expected),
            "{scenario}: {status:?}\nstderr: {stderr}"
        );
    }
}

/// ADDED FOR PHUX. The whole reason this crate exists: when the client
/// dies on a fatal signal with the alt screen up, the terminal must be handed
/// back usable. Asserts the real bytes reach fd 2 from signal context.
#[test]
fn fatal_signal_writes_restore_sequence_to_stderr() {
    let (_status, _stdout, stderr) = run_scenario("sigsegv_tui");

    let restore = phux_crash::terminal::RESTORE_SEQ;
    let restore_str = std::str::from_utf8(restore).expect("RESTORE_SEQ is UTF-8");
    assert!(
        stderr.contains(restore_str),
        "a fatal signal with escape restore armed must emit the full restore \
         sequence to stderr; got {stderr:?}"
    );
}

/// ADDED FOR PHUX. A client enters the alt screen before it handles SIGTERM
/// itself, and one that comes in between must not leave the terminal raw.
#[test]
fn a_signal_to_end_restores_the_terminal_until_it_is_handled() {
    use std::os::unix::process::ExitStatusExt;

    for (scenario, ended_by, restores) in [
        ("sigterm_tui", Some(libc::SIGTERM), true),
        ("sigterm_after_disable", Some(libc::SIGTERM), false),
        ("sigterm_handled", None, false),
        ("sigterm_ignored", None, false),
    ] {
        let (status, _stdout, stderr) = run_scenario(scenario);
        assert_eq!(status.signal(), ended_by, "{scenario}: {status:?}");
        assert_eq!(stderr.contains("\x1b[?1049l"), restores, "{scenario}");
    }
}

/// ADDED FOR PHUX. With `2>log` the terminal is still the one to restore.
#[test]
fn a_crash_restores_the_terminal_when_stderr_is_elsewhere() {
    use std::io::Read;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    let (mut master, mut slave) = (-1, -1);
    // SAFETY: the two out-pointers are valid, and the rest may be null.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: `openpty` just made both, and nothing else owns them.
    let (mut master, slave) = unsafe {
        (
            std::fs::File::from_raw_fd(master),
            OwnedFd::from_raw_fd(slave),
        )
    };

    // macOS throws away what is unread once nobody holds the terminal.
    let held = slave.try_clone().expect("a second handle");
    let mut child = scenario_command("sigsegv_tui");
    child.stdout(slave);
    let output = child.output().expect("failed to spawn subprocess");
    drop(child);
    // SAFETY: `master` is open, and this only sets a flag of it.
    let set = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    assert_eq!(set, 0, "{}", std::io::Error::last_os_error());
    let mut painted = Vec::new();
    // Ends with an error when all is read, as the terminal is still held.
    let _ = master.read_to_end(&mut painted);
    drop(held);
    let restore = phux_crash::terminal::RESTORE_SEQ;
    let holds = |bytes: &[u8]| bytes.windows(restore.len()).any(|part| part == restore);
    assert!(holds(&painted), "{:?}", String::from_utf8_lossy(&painted));
    assert!(!holds(&output.stderr));
}

/// ADDED FOR PHUX. The mirror of the above: after `RawModeGuard::drop` has
/// disarmed escape restoration, a crash must leave the normal screen alone.
#[test]
fn fatal_signal_after_disable_writes_no_escape_codes() {
    let (_status, _stdout, stderr) = run_scenario("sigsegv_after_disable");

    assert!(
        !stderr.contains("\x1b[?1049l"),
        "with escape restore disarmed, a crash must not emit DECSET resets; \
         got {stderr:?}"
    );
}
