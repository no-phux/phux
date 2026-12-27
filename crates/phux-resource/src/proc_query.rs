//! Kernel process introspection,
//! best-effort like [`crate::cwd_query`]: any failure yields `None`.
//!
//! [`foreground_pgid`] (`tcgetpgrp` via `nix`) finds the process group
//! owning a tty; [`process_argv`] reads its argv (Linux
//! `/proc/<pid>/cmdline`, macOS `sysctl(KERN_PROCARGS2)`) and
//! [`process_env`] the named variables of its environment (Linux
//! `/proc/<pid>/environ`, the same macOS blob). Screen content is never
//! read, pgids and argv are logged at `trace` at most, and environment
//! values are never logged.

#![allow(
    clippy::similar_names,
    reason = "`argc` and `argv` are the kernel's own names for these two fields of \
              KERN_PROCARGS2; renaming them for the linter's benefit would obscure the format"
)]

use std::os::fd::RawFd;

/// The environment variable the server injects into every pane: that pane's
/// local wire id, written as bare digits (`5`) so shell hooks can prefix `@`
/// themselves.
///
/// Every descendant inherits it, so it is only a claim:
/// `phux_client::own_pane` confirms it.
pub const TERMINAL_ID_ENV: &str = "PHUX_TERMINAL_ID";

/// The socket of the server that gave that id. `PHUX_SOCKET` is a setting, and
/// names another server where somebody set it so.
pub const TERMINAL_SERVER_ENV: &str = "PHUX_TERMINAL_SERVER";

/// The line discipline of a tty, as [`line_modes`] reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineModes {
    /// Canonical (line) mode: the foreground reads whole lines, as a shell's
    /// `read` does. A line editor at a shell prompt and a full-screen program
    /// both leave it, to read keys.
    pub line: bool,
    /// A password prompt: echo off in line mode, as `sudo`, `ssh` and
    /// `read -s` set it. A full-screen program that turns echo off also
    /// leaves line mode, so it never reads as one.
    pub password: bool,
}

/// The modes of the tty behind `master_fd`; `None` when they can't be read.
#[must_use]
pub fn line_modes(master_fd: RawFd) -> Option<LineModes> {
    use nix::sys::termios::LocalFlags;
    if master_fd < 0 {
        return None;
    }
    // SAFETY: as in `foreground_pgid`: the actor's own live master fd,
    // borrowed for this call only; a bad fd is `EBADF`, mapped to `None`.
    let borrowed = unsafe { std::os::fd::BorrowedFd::borrow_raw(master_fd) };
    let modes = nix::sys::termios::tcgetattr(borrowed).ok()?.local_flags;
    let line = modes.contains(LocalFlags::ICANON);
    Some(LineModes {
        line,
        password: line && !modes.contains(LocalFlags::ECHO),
    })
}

/// Whether this process was started to ignore `signal`, as `nohup` does.
#[must_use]
pub fn ignores(signal: i32) -> bool {
    let mut now = std::mem::MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: it only reads the setting into `now`, whose zeroes are a valid
    // one. A signal that there is not leaves it as it was.
    let now = unsafe {
        libc::sigaction(signal, std::ptr::null(), now.as_mut_ptr());
        now.assume_init()
    };
    now.sa_sigaction == libc::SIG_IGN
}

/// Foreground process group of the tty behind `master_fd`, or `None`.
#[must_use]
pub fn foreground_pgid(master_fd: RawFd) -> Option<i32> {
    if master_fd < 0 {
        return None;
    }
    // SAFETY: `master_fd` is the actor's own live master fd; the borrow is
    // used only for this call and never stored. A bad fd yields `EBADF`,
    // mapped to `None`.
    let borrowed = unsafe { std::os::fd::BorrowedFd::borrow_raw(master_fd) };
    nix::unistd::tcgetpgrp(borrowed)
        .ok()
        .map(nix::unistd::Pid::as_raw)
        .filter(|pgid| *pgid > 0)
}

/// The argv of `pid`, or `None`.
#[must_use]
pub fn process_argv(pid: i32) -> Option<Vec<String>> {
    if pid <= 0 {
        return None;
    }
    platform::process_argv(pid)
}

/// The variables of `pid`'s environment named in `names`, in `names` order.
///
/// Unset names are skipped; `None` when the environment cannot be read
/// (gone, another user's, or unsupported here). Only the named variables
/// are kept: the rest of the environment, which may hold secrets, never
/// leaves this function. The kernel's copy is the environment the process
/// started with.
#[must_use]
pub fn process_env(pid: i32, names: &[&str]) -> Option<Vec<(String, String)>> {
    if pid <= 0 {
        return None;
    }
    platform::process_env(pid, names)
}

/// The `NAME=value` entries among `entries` whose name is in `names`, in
/// `names` order; the first entry wins for a repeated name.
fn pick_env<'a>(entries: impl Iterator<Item = &'a [u8]>, names: &[&str]) -> Vec<(String, String)> {
    let mut found: Vec<Option<String>> = vec![None; names.len()];
    for entry in entries {
        let Some(eq) = entry.iter().position(|b| *b == b'=') else {
            continue;
        };
        let (name, value) = (&entry[..eq], &entry[eq + 1..]);
        if let Some(slot) = names.iter().position(|wanted| wanted.as_bytes() == name)
            && found[slot].is_none()
        {
            found[slot] = Some(String::from_utf8_lossy(value).into_owned());
        }
    }
    names
        .iter()
        .zip(found)
        .filter_map(|(name, value)| Some(((*name).to_owned(), value?)))
        .collect()
}

/// A process's display name: argv0's basename without a login dash. The
/// only part of argv that may leave the server; `None` if empty.
#[must_use]
pub fn argv0_name(argv: &[String]) -> Option<String> {
    let first = argv.first()?;
    let base = first.rsplit('/').next().unwrap_or(first);
    let name = base.trim_start_matches('-');
    (!name.is_empty()).then(|| name.to_owned())
}

/// `pid`'s start time in a platform unit; `None` is "no answer".
///
/// Linux reports clock ticks since boot, macOS microseconds since the epoch.
/// Compared only for equality; pairs with a recycled pid to tell processes
/// apart.
#[must_use]
pub fn process_start_time(pid: i32) -> Option<u64> {
    if pid <= 0 {
        return None;
    }
    start::start_time(pid)
}

/// Whether `pid` has ended and nobody has collected it.
///
/// In a container whose first program collects nothing, its number stays
/// taken for good. macOS answers no question about such a one
/// ([`process_start_time`]).
#[must_use]
pub fn has_ended(pid: i32) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"));
    stat.is_ok_and(|stat| start::is_over(&stat))
}

/// `pid`'s start time in Unix ms (Linux adds `/proc/stat` `btime`, read
/// once, so it is stable per process to within a second of absolute
/// error).
#[must_use]
pub fn process_start_ms(pid: i32) -> Option<u64> {
    if pid <= 0 {
        return None;
    }
    start::start_ms(pid)
}

/// `pid`'s parent, or `None` (gone, or no answer on this platform).
/// Linux reads `/proc/<pid>/stat` field 4; macOS asks `proc_pidinfo`.
#[must_use]
pub fn process_parent(pid: i32) -> Option<i32> {
    if pid <= 0 {
        return None;
    }
    start::parent(pid)
}

/// Start-time queries: macOS `PROC_PIDTBSDINFO` via `libc`, Linux `/proc`
/// plus `sysconf(_SC_CLK_TCK)`.
mod start {
    /// Field 22 (`starttime`) of `/proc/<pid>/stat`. `comm` may contain
    /// spaces and parentheses, so parse after the last `)`. Compiled
    /// everywhere so it is tested everywhere.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(
            dead_code,
            reason = "compiled everywhere so the parser is covered off a Linux CI leg"
        )
    )]
    pub(super) fn parse_stat_starttime(stat: &str) -> Option<u64> {
        /// `starttime` is field 22; the first field after the `)` is field 3.
        const STARTTIME_INDEX_AFTER_COMM: usize = 22 - 3;
        let after_comm = stat.rsplit_once(')')?.1;
        after_comm
            .split_whitespace()
            .nth(STARTTIME_INDEX_AFTER_COMM)?
            .parse::<u64>()
            .ok()
    }

    /// Field 3 of `/proc/<pid>/stat`: a zombie, or one that is just going.
    pub(super) fn is_over(stat: &str) -> bool {
        let after_comm = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
        matches!(after_comm.split_whitespace().next(), Some("Z" | "X"))
    }

    /// The `btime` line of `/proc/stat`: boot time in whole Unix seconds.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(
            dead_code,
            reason = "compiled everywhere so the parser is covered off a Linux CI leg"
        )
    )]
    pub(super) fn parse_btime(proc_stat: &str) -> Option<u64> {
        proc_stat
            .lines()
            .find_map(|line| line.strip_prefix("btime "))
            .and_then(|secs| secs.trim().parse::<u64>().ok())
    }

    /// Clock ticks since boot to Unix ms; `None` on a zero rate or overflow.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(
            dead_code,
            reason = "compiled everywhere so the conversion is covered off a Linux CI leg"
        )
    )]
    pub(super) fn ticks_since_boot_to_unix_ms(
        ticks: u64,
        boot_secs: u64,
        ticks_per_sec: u64,
    ) -> Option<u64> {
        if ticks_per_sec == 0 {
            return None;
        }
        let since_boot_ms = ticks.checked_mul(1000)? / ticks_per_sec;
        boot_secs.checked_mul(1000)?.checked_add(since_boot_ms)
    }

    /// `sysconf(_SC_CLK_TCK)` (compiled on all Unix for type-checking).
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "only Linux reports start times in clock ticks")
    )]
    pub(super) fn clock_ticks_per_second() -> Option<u64> {
        nix::unistd::sysconf(nix::unistd::SysconfVar::CLK_TCK)
            .ok()
            .flatten()
            .and_then(|ticks| u64::try_from(ticks).ok())
            .filter(|ticks| *ticks > 0)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn start_time(pid: i32) -> Option<u64> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        parse_stat_starttime(&stat)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn start_ms(pid: i32) -> Option<u64> {
        let ticks = start_time(pid)?;
        ticks_since_boot_to_unix_ms(ticks, boot_secs()?, clock_ticks_per_second()?)
    }

    /// Boot time from `/proc/stat`, read once so a clock step cannot change
    /// a process's start; failures are not cached.
    #[cfg(target_os = "linux")]
    fn boot_secs() -> Option<u64> {
        static BOOT_SECS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        if let Some(secs) = BOOT_SECS.get() {
            return Some(*secs);
        }
        let secs = parse_btime(&std::fs::read_to_string("/proc/stat").ok()?)?;
        Some(*BOOT_SECS.get_or_init(|| secs))
    }

    /// `proc_pidinfo(PROC_PIDTBSDINFO)` for `pid`.
    #[cfg(target_os = "macos")]
    fn bsd_info(pid: i32) -> Option<libc::proc_bsdinfo> {
        // SAFETY: `proc_bsdinfo` is a plain C struct of integers and char
        // arrays; all-zero is a valid value for every field.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = i32::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
        // SAFETY: `info` is an owned, zeroed, aligned `proc_bsdinfo` and
        // `size` is its exact size, so the kernel cannot overrun it. A short
        // write (dead pid, EPERM) is treated as no answer.
        let written = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                std::ptr::addr_of_mut!(info).cast::<std::os::raw::c_void>(),
                size,
            )
        };
        (written >= size).then_some(info)
    }

    /// The start time as microseconds (seconds alone would miss a
    /// same-second pgid reuse).
    #[cfg(target_os = "macos")]
    pub(super) fn start_time(pid: i32) -> Option<u64> {
        let info = bsd_info(pid)?;
        Some(
            info.pbi_start_tvsec
                .saturating_mul(1_000_000)
                .saturating_add(info.pbi_start_tvusec),
        )
    }

    /// `PROC_PIDT_SHORTBSDINFO`: unlike [`bsd_info`] it answers for another
    /// user's process, so a walk passes `sudo` and `login`.
    #[cfg(target_os = "macos")]
    pub(super) fn parent(pid: i32) -> Option<i32> {
        // SAFETY: `proc_bsdshortinfo` is a plain C struct of integers and a
        // char array; all-zero is a valid value for every field.
        let mut info: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
        let size = i32::try_from(std::mem::size_of::<libc::proc_bsdshortinfo>()).ok()?;
        // SAFETY: as in `bsd_info`: `info` is owned and `size` is its size.
        let written = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDT_SHORTBSDINFO,
                0,
                std::ptr::addr_of_mut!(info).cast::<std::os::raw::c_void>(),
                size,
            )
        };
        (written >= size)
            .then(|| i32::try_from(info.pbsi_ppid).ok())
            .flatten()
    }

    /// Field 4 (`ppid`) of `/proc/<pid>/stat`, parsed after the last `)`.
    #[cfg(target_os = "linux")]
    pub(super) fn parent(pid: i32) -> Option<i32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let after_comm = stat.rsplit_once(')')?.1;
        after_comm.split_whitespace().nth(1)?.parse().ok()
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub(super) const fn parent(_pid: i32) -> Option<i32> {
        None
    }

    /// macOS already reports wall-clock microseconds.
    #[cfg(target_os = "macos")]
    pub(super) fn start_ms(pid: i32) -> Option<u64> {
        start_time(pid).map(|micros| micros / 1000)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub(super) const fn start_time(_pid: i32) -> Option<u64> {
        None
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub(super) const fn start_ms(_pid: i32) -> Option<u64> {
        None
    }
}

#[cfg(target_os = "linux")]
mod platform {
    /// `/proc/<pid>/cmdline`: NUL-separated argv; empty (kernel thread) is
    /// no answer.
    pub(super) fn process_argv(pid: i32) -> Option<Vec<String>> {
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let argv: Vec<String> = raw
            .split(|b| *b == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect();
        (!argv.is_empty()).then_some(argv)
    }

    /// `/proc/<pid>/environ`: NUL-separated `NAME=value` entries.
    pub(super) fn process_env(pid: i32, names: &[&str]) -> Option<Vec<(String, String)>> {
        let raw = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
        Some(super::pick_env(raw.split(|b| *b == 0), names))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ptr;

    /// `sysctl(KERN_PROCARGS2)`: `[argc: i32][exec_path\0][padding]
    /// [argv...\0][env...]`; read exactly `argc` strings, else `None`.
    pub(super) fn process_argv(pid: i32) -> Option<Vec<String>> {
        let buf = procargs2(pid)?;
        parse_procargs2(&buf).map(|(argv, _)| argv)
    }

    /// The environment that follows argv in the same blob, up to the first
    /// empty string.
    pub(super) fn process_env(pid: i32, names: &[&str]) -> Option<Vec<(String, String)>> {
        let buf = procargs2(pid)?;
        let (_, env_start) = parse_procargs2(&buf)?;
        let entries = buf
            .get(env_start..)?
            .split(|b| *b == 0)
            .take_while(|entry| !entry.is_empty());
        Some(super::pick_env(entries, names))
    }

    /// Fetch the raw `KERN_PROCARGS2` blob for `pid`.
    fn procargs2(pid: i32) -> Option<Vec<u8>> {
        let mut mib: [libc::c_int; 3] = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size: libc::size_t = 0;

        // SAFETY: `mib` has 3 ints matching `namelen`; NULL `oldp` is the
        // size query, so the kernel writes only `size`.
        let rc = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                ptr::null_mut(),
                ptr::addr_of_mut!(size),
                ptr::null_mut(),
                0,
            )
        };
        if rc != 0 || size == 0 {
            return None;
        }

        let mut buf = vec![0u8; size];
        // SAFETY: `buf` is an owned `size`-byte allocation and `size` is
        // passed as `oldlenp`, so the kernel writes at most `size` bytes.
        let rc = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                buf.as_mut_ptr().cast::<libc::c_void>(),
                ptr::addr_of_mut!(size),
                ptr::null_mut(),
                0,
            )
        };
        if rc != 0 {
            return None;
        }
        buf.truncate(size);
        Some(buf)
    }

    /// Pure parser for the `KERN_PROCARGS2` layout: argv, and the offset
    /// in `buf` where the environment starts.
    fn parse_procargs2(buf: &[u8]) -> Option<(Vec<String>, usize)> {
        const ARGC_LEN: usize = 4;
        let argc_bytes: [u8; ARGC_LEN] = buf.get(..ARGC_LEN)?.try_into().ok()?;
        let argc = usize::try_from(i32::from_ne_bytes(argc_bytes)).ok()?;
        if argc == 0 {
            return None;
        }

        let rest = buf.get(ARGC_LEN..)?;
        // Skip the exec path (NUL-terminated) ...
        let exec_end = rest.iter().position(|b| *b == 0)?;
        let mut cursor = exec_end + 1;
        // ... and the NUL padding the kernel inserts to realign argv.
        while rest.get(cursor) == Some(&0) {
            cursor += 1;
        }

        let mut argv = Vec::with_capacity(argc);
        for _ in 0..argc {
            let tail = rest.get(cursor..)?;
            let end = tail.iter().position(|b| *b == 0).unwrap_or(tail.len());
            argv.push(String::from_utf8_lossy(&tail[..end]).into_owned());
            cursor += end + 1;
        }
        Some((argv, ARGC_LEN + cursor))
    }

    #[cfg(test)]
    mod tests {
        use super::parse_procargs2;

        #[test]
        fn the_environment_starts_after_argv() {
            let raw = blob(1, "/bin/x", 2, &["x"]);
            let (_, env_start) = parse_procargs2(&raw).expect("parses");
            assert_eq!(&raw[env_start..], b"PATH=/usr/bin\0");
        }

        fn blob(argc: i32, exec_path: &str, pad: usize, argv: &[&str]) -> Vec<u8> {
            let mut out = argc.to_ne_bytes().to_vec();
            out.extend_from_slice(exec_path.as_bytes());
            out.push(0);
            out.extend(std::iter::repeat_n(0u8, pad));
            for arg in argv {
                out.extend_from_slice(arg.as_bytes());
                out.push(0);
            }
            out.extend_from_slice(b"PATH=/usr/bin\0");
            out
        }

        #[test]
        fn parses_argv_past_exec_path_and_padding() {
            let raw = blob(2, "/usr/local/bin/node", 6, &["node", "/opt/cli.js"]);
            let (argv, _) = parse_procargs2(&raw).expect("parses");
            assert_eq!(argv, vec!["node".to_owned(), "/opt/cli.js".to_owned()]);
        }

        #[test]
        fn truncated_and_degenerate_blobs_are_none() {
            assert!(parse_procargs2(&[]).is_none());
            assert!(parse_procargs2(&[1, 2]).is_none());
            assert!(parse_procargs2(&0i32.to_ne_bytes()).is_none(), "argc 0");
            // argc claims 3 args but the blob holds none.
            let mut raw = 3i32.to_ne_bytes().to_vec();
            raw.extend_from_slice(b"/bin/x\0");
            assert!(parse_procargs2(&raw).is_none());
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    pub(super) fn process_argv(_pid: i32) -> Option<Vec<String>> {
        None
    }

    pub(super) fn process_env(_pid: i32, _names: &[&str]) -> Option<Vec<(String, String)>> {
        None
    }
}

#[cfg(test)]
mod start_tests;

#[cfg(test)]
mod tests;

mod identity;

#[cfg(test)]
use identity::parse_boot_id;
pub use identity::{boot_id, is_there, proc_identity};

mod exe;

pub use exe::{process_executable, running_programs, runs_replaced_executable};

mod tree;

pub use tree::{Ancestry, ancestry, background_descendant, group_members, lineage};

mod ports;

pub use ports::listening_ports;
