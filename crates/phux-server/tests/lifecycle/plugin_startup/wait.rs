//! Polling helpers: process liveness, pid files and deadlines.

use std::path::Path;
use std::time::{Duration, Instant};

pub(super) fn alive(pid: i32) -> bool {
    // SAFETY: `kill` has no memory-safety preconditions, signal 0 only
    // checks existence, and `pid > 0` keeps it off process groups.
    pid > 0 && unsafe { libc::kill(pid, 0) == 0 }
}

/// Whether `parent` has a child process whose executable is `name`.
pub(super) fn child_named(parent: i32, name: &str) -> bool {
    std::process::Command::new("pgrep")
        .args(["-x", "-P", &parent.to_string(), name])
        .stdout(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The pid a sidecar's `echo $$ > pid` wrote. The shell creates the file
/// before it writes it, so wait for a whole number, not just the file.
pub(super) async fn wait_pid(path: &Path) -> i32 {
    let read = || std::fs::read_to_string(path).ok()?.trim().parse().ok();
    assert!(
        wait_until(Duration::from_secs(10), || read().is_some()).await,
        "{} never held a pid",
        path.display()
    );
    read().unwrap()
}

/// Wait until generation `n` has exited and the supervisor has waited it.
///
/// `kill(pid, 0)` stays true for a zombie, so `!alive` means the supervisor
/// has already run `try_wait` and armed the next backoff. Real time is the
/// deadline: this runs while tokio time is paused.
pub(super) async fn wait_reaped_generation(starts: &Path, live: &Path, n: usize) {
    let ok = wait_real(Duration::from_secs(8), || {
        read_lines(starts).len() >= n
            && std::fs::read_to_string(live)
                .ok()
                .and_then(|text| text.trim().parse::<i32>().ok())
                .is_some_and(|pid| !alive(pid))
    })
    .await;
    assert!(
        ok,
        "generation {n} was not reaped; lines={:?} live={}",
        read_lines(starts),
        std::fs::read_to_string(live).unwrap_or_default()
    );
}

pub(super) async fn wait_real(limit: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        tokio::task::yield_now().await;
    }
    pred()
}

pub(super) async fn wait_until(limit: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    pred()
}

pub(super) async fn wait_file(path: &Path) {
    assert!(
        wait_until(Duration::from_secs(10), || path.is_file()).await,
        "{} never appeared",
        path.display()
    );
}

pub(super) fn read_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

pub(super) fn fresh_pid(path: &Path, previous: i32) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<i32>().ok())
        .is_some_and(|pid| pid != previous && alive(pid))
}
