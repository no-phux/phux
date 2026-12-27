//! Which binary a process runs, and whether that is still the one installed at
//! its path.

use std::path::{Path, PathBuf};

/// The program that `pid` runs, as the system says it. `None` when it does not
/// say. Linux adds ` (deleted)` to one whose file has gone.
#[must_use]
pub fn process_executable(pid: i32) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStringExt as _;
        let mut path = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let len = u32::try_from(path.len()).ok()?;
        // SAFETY: `path` is writable for `len` bytes.
        let written = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), len) };
        path.truncate(usize::try_from(written).ok().filter(|&n| n > 0)?);
        Some(std::ffi::OsString::from_vec(path).into())
    }
    #[cfg(not(target_os = "macos"))]
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// The program of each process whose program the system tells.
#[must_use]
pub fn running_programs() -> Vec<PathBuf> {
    pids().into_iter().filter_map(process_executable).collect()
}

#[cfg(target_os = "macos")]
fn pids() -> Vec<i32> {
    // SAFETY: a null buffer asks only how many there are.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    // Some may start in between.
    let mut pids = vec![0_i32; usize::try_from(count).unwrap_or(0) + 64];
    let Ok(bytes) = i32::try_from(std::mem::size_of_val(pids.as_slice())) else {
        return Vec::new();
    };
    // SAFETY: `pids` is writable for `bytes` bytes.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(usize::try_from(count).unwrap_or(0));
    pids
}

#[cfg(not(target_os = "macos"))]
fn pids() -> Vec<i32> {
    let entries = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    entries
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect()
}

/// Whether `pid` runs an older image than the file now at `installed`,
/// because `phux update` or a package manager replaced that file after the
/// process started. `None` when either cannot be read.
///
/// Linux compares the inode `/proc/<pid>/exe` names (a replaced image's
/// link still resolves) with the file's. Elsewhere there is no such link,
/// so the file's `ctime` (which install tools cannot backdate, unlike
/// `mtime`) after the process's start time is the answer.
#[must_use]
pub fn runs_replaced_executable(pid: i32, installed: &Path) -> Option<bool> {
    use std::os::unix::fs::MetadataExt as _;
    let now = std::fs::metadata(installed).ok()?;
    if cfg!(target_os = "linux") {
        let running = std::fs::metadata(format!("/proc/{pid}/exe")).ok()?;
        return Some((running.dev(), running.ino()) != (now.dev(), now.ino()));
    }
    let started = super::process_start_ms(pid)?;
    let changed_ms = now.ctime().checked_mul(1000)? + now.ctime_nsec() / 1_000_000;
    Some(u64::try_from(changed_ms).ok()? > started)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_knows_the_program_of_this_process() {
        let own = i32::try_from(std::process::id()).ok();
        let program = own.and_then(process_executable);
        assert_eq!(
            program.and_then(|path| path.canonicalize().ok()),
            std::env::current_exe()
                .and_then(|path| path.canonicalize())
                .ok(),
        );
    }

    /// A process keeps its image when the file at its path is replaced by
    /// rename, as `phux update` does; until then it runs the installed one.
    /// macOS kills a copied system binary, so the "installed" file starts
    /// as a symlink to the shell, which runs under any name (the coreutils of
    /// some systems do not), and is replaced by a fresh script.
    #[test]
    fn a_replaced_binary_is_seen_after_the_swap_and_not_before() {
        let dir = tempfile::tempdir().expect("tempdir");
        let exe = dir.path().join("sleeper");
        std::os::unix::fs::symlink("/bin/sh", &exe).expect("link");
        let mut child = std::process::Command::new(&exe)
            .args(["-c", "read -r line"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("spawn");
        let pid = i32::try_from(child.id()).expect("pid");
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(runs_replaced_executable(pid, &exe), Some(false));
        let next = dir.path().join("sleeper.new");
        std::fs::write(&next, "#!/bin/sh\n").expect("write");
        std::fs::rename(&next, &exe).expect("swap");
        assert_eq!(runs_replaced_executable(pid, &exe), Some(true));
        assert_eq!(
            runs_replaced_executable(pid, &dir.path().join("gone")),
            None
        );
        assert!(matches!(child.try_wait(), Ok(None)), "still running");
        let _ = child.kill();
        let _ = child.wait();
    }
}
