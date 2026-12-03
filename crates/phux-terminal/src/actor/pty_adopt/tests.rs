//! Adoption tests against a real PTY.
//!
//! `child_and_master_fd_survive_execve` re-execs this test binary through
//! three stages, selected by `PPA_ROUNDTRIP_STAGE`:
//!
//! - **orchestrate** (no env): run this binary as the `lead` stage and
//!   assert it prints the pass marker.
//! - **lead**: open a PTY, spawn a ticking child, clear `FD_CLOEXEC` on the
//!   master, then `execve` this binary as `resume`, handing off the master
//!   fd number and child PID via env. The child stays alive and stays ours.
//! - **resume**: adopt the inherited fd and PID, confirm the child is still
//!   running and its bytes still flow, then exit.

use super::{AdoptedChild, AdoptedMaster, ECHILD_EXIT_SIGNAL_NAME};
use portable_pty::{Child, ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::Write;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const STAGE: &str = "PPA_ROUNDTRIP_STAGE";
const FD: &str = "PPA_ROUNDTRIP_FD";
const PID: &str = "PPA_ROUNDTRIP_PID";
const TEST: &str = "actor::pty_adopt::tests::child_and_master_fd_survive_execve";
const MARKER: &str = "ROUNDTRIP_PASS";

/// pid 1 is never this test process's child, so `waitpid` fails with
/// `ECHILD`. That must read as "gone, cause unknown", not as a clean
/// `exit 0` an exit-code reader would believe.
#[test]
fn echild_is_unknown_status_not_zero() {
    let mut child = AdoptedChild::new(1);
    let status = child
        .try_wait()
        .expect("ECHILD is a terminal status, not an error")
        .expect("ECHILD stops polling");
    assert!(!status.success(), "ECHILD must not claim success");
    assert_eq!(status.signal(), Some(ECHILD_EXIT_SIGNAL_NAME));
    // Cached: a second poll reports the same unknown status.
    let again = child.try_wait().expect("cached").expect("cached");
    assert_eq!(again.signal(), Some(ECHILD_EXIT_SIGNAL_NAME));
}

/// The adopted trait objects drive a real PTY from `(raw_fd, pid)` alone:
/// read, write, resize, and child reaping.

#[test]
fn adopts_master_and_child_from_fd_and_pid() {
    // 1. A real PTY + a real child, the normal portable-pty way.
    let sys = native_pty_system();
    let pair = sys
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();

    let mut cmd = CommandBuilder::new("sh");
    cmd.arg("-c");
    // Echo each line back with a marker; quit on a sentinel.
    cmd.arg("while IFS= read -r line; do echo \"got:$line\"; done");
    let child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave); // child holds the only slave fd now.

    let pid = i32::try_from(child.process_id().unwrap()).unwrap();
    let master_fd = pair.master.as_raw_fd().unwrap();

    // 2. Recover the master as a *bare* fd (dup, as if inherited across
    //    execve), then throw away every portable-pty handle. From here on the
    //    only state we have is `(dup_fd, pid)` — exactly the resume situation.
    // SAFETY: `dup` returns a fresh owned descriptor for the same master.
    let dup_fd = unsafe { libc::dup(master_fd) };
    assert!(
        dup_fd >= 0,
        "dup failed: {}",
        std::io::Error::last_os_error()
    );
    drop(pair.master);
    drop(child); // std Child drop does not reap; we become the sole reaper.

    // SAFETY: `dup_fd` is an owned PTY master descriptor we just created.
    let master = AdoptedMaster::new(unsafe { OwnedFd::from_raw_fd(dup_fd) });
    let mut adopted_child = AdoptedChild::new(pid);

    // 3. The child survived losing portable-pty's handles: still running.
    assert!(
        matches!(adopted_child.try_wait(), Ok(None)),
        "adopted child should be alive"
    );

    // 4. Write through the adopted master, read the echo back through it.
    let reader = master.try_clone_reader().unwrap();
    {
        let mut writer = master.take_writer().unwrap();
        writer.write_all(b"hello\n").unwrap();
        writer.flush().unwrap();
    }
    assert!(
        read_until(reader, "got:hello", OUTPUT_DEADLINE),
        "expected the child's echo through the adopted master"
    );

    // 5. Resize via the adopted master takes effect (TIOCSWINSZ/TIOCGWINSZ).
    master
        .resize(PtySize {
            rows: 40,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let size = master.get_size().unwrap();
    assert_eq!((size.rows, size.cols), (40, 100));

    // 6. process_group_leader resolves to a real pgrp on the live tty.
    assert!(master.process_group_leader().is_some());

    // 7. Kill + reap through the adopted child.
    adopted_child.kill().unwrap();
    let status = adopted_child.wait().unwrap();
    assert!(!status.success(), "SIGKILL is not a success exit");
    // Cached: a second wait returns the same status, not an ECHILD error.
    assert!(adopted_child.wait().is_ok());
}

#[test]
fn child_and_master_fd_survive_execve() {
    match std::env::var(STAGE).ok().as_deref() {
        None => orchestrate(),
        Some("lead") => lead(),
        Some("resume") => resume(),
        Some(other) => panic!("unknown stage {other}"),
    }
}

/// Stage 0: run a fresh copy of this binary as the `lead` stage, capture its
/// output, and assert it reported success.
fn orchestrate() {
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(exe)
        .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
        .env(STAGE, "lead")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && stdout.contains(MARKER),
        "execve round-trip failed (status {:?})\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}",
        out.status,
    );
}

/// Stage 1: own a PTY + child, then `execve` into the `resume` stage with the
/// master fd and child PID handed off via env. Never returns on success.
fn lead() -> ! {
    let sys = native_pty_system();
    let pair = sys
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();

    let mut cmd = CommandBuilder::new("sh");
    cmd.arg("-c");
    cmd.arg("while true; do printf 'TICK\\n'; sleep 0.1; done");
    let child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave);

    let pid = child.process_id().unwrap();
    let master_fd = pair.master.as_raw_fd().unwrap();
    clear_cloexec(master_fd);

    // Leak the portable-pty handles: their Drop would close the master
    // (EOF-ing the child) and we want the bare fd to survive untouched across
    // the exec. The child stays alive regardless — it's a separate process.
    std::mem::forget(pair.master);
    std::mem::forget(child);

    let exe = std::env::current_exe().unwrap();
    let err = Command::new(exe)
        .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
        .env(STAGE, "resume")
        .env(FD, master_fd.to_string())
        .env(PID, pid.to_string())
        .exec(); // replaces this process image in place
    panic!("execve into resume stage failed: {err}");
}

/// Stage 2 (post-exec image): re-adopt the inherited fd + PID and verify the
/// child survived our parent's `execve` and still drives the master.
fn resume() -> ! {
    let fd: RawFd = std::env::var(FD).unwrap().parse().unwrap();
    let pid: libc::pid_t = std::env::var(PID).unwrap().parse().unwrap();

    // SAFETY: `fd` is the inherited PTY master (FD_CLOEXEC cleared by `lead`),
    // owned solely by this process now.
    let master = unsafe { AdoptedMaster::from_raw_fd(fd) };
    let mut child = AdoptedChild::new(pid);

    let alive = matches!(child.try_wait(), Ok(None));
    let reader = master.try_clone_reader().unwrap();
    let flowing = read_until(reader, "TICK", OUTPUT_DEADLINE);

    // Don't leak the ticking child out of the test run.
    let _ = child.kill();
    let _ = child.wait();

    let mut stdout = std::io::stdout();
    if alive && flowing {
        let _ = writeln!(stdout, "{MARKER}");
    } else {
        let _ = writeln!(stdout, "ROUNDTRIP_FAIL alive={alive} flowing={flowing}");
    }
    let _ = stdout.flush();
    std::process::exit(i32::from(!(alive && flowing)));
}

fn clear_cloexec(fd: RawFd) {
    // SAFETY: F_GETFD/F_SETFD on a descriptor we own; no memory concerns.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        assert!(flags != -1, "F_GETFD: {}", std::io::Error::last_os_error());
        let rc = libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
        assert!(rc != -1, "F_SETFD: {}", std::io::Error::last_os_error());
    }
}

/// Ceiling for "the adopted child should have echoed by now" waits. Sized to
/// be unreachable: the assertion is that output appears, not how fast.
const OUTPUT_DEADLINE: Duration = Duration::from_secs(30);

/// Read `reader` on a thread until the accumulated output contains `needle`
/// or `timeout` passes.
fn read_until<R: std::io::Read + Send + 'static>(
    mut reader: R,
    needle: &str,
    timeout: Duration,
) -> bool {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut acc = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    acc.extend_from_slice(&buf[..n]);
                    if tx.send(String::from_utf8_lossy(&acc).into_owned()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let deadline = Instant::now() + timeout;
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(remaining) {
            Ok(seen) if seen.contains(needle) => return true,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    false
}
