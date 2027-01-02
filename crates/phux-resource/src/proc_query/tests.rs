//! argv, environment, and foreground-group queries.

use super::{LineModes, argv0_name, foreground_pgid, line_modes, process_argv};

#[test]
fn argv0_name_is_the_basename_without_a_login_dash() {
    let argv = |args: &[&str]| args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        argv0_name(&argv(&["/bin/sleep", "30"])),
        Some("sleep".to_owned())
    );
    assert_eq!(argv0_name(&argv(&["-zsh"])), Some("zsh".to_owned()));
    assert_eq!(
        argv0_name(&argv(&["vim", "secret.txt"])),
        Some("vim".to_owned())
    );
    assert_eq!(argv0_name(&[]), None);
    assert_eq!(argv0_name(&argv(&["/usr/bin/"])), None);
}

/// A non-tty fd has no foreground group: `None`, not an error.
#[test]
fn foreground_pgid_on_a_non_tty_is_none() {
    use std::os::fd::AsRawFd;
    let file = tempfile::tempfile().expect("temp file");
    assert_eq!(foreground_pgid(file.as_raw_fd()), None);
}

/// The master reads the modes the slave's program set: a shell's `read`
/// is line mode, a `sudo` prompt (echo off, line mode) is a password, and a
/// full-screen program or a line editor (raw mode) is neither.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn line_modes_reads_the_slaves_echo_and_line_modes() -> Result<(), Box<dyn std::error::Error>> {
    use nix::sys::termios::{LocalFlags, SetArg, tcgetattr, tcsetattr};
    use std::os::fd::AsRawFd;
    let pty = nix::pty::openpty(None, None)?;
    let master = pty.master.as_raw_fd();
    let set = |echo: bool, canonical: bool| -> nix::Result<()> {
        let mut modes = tcgetattr(&pty.slave)?;
        modes.local_flags.set(LocalFlags::ECHO, echo);
        modes.local_flags.set(LocalFlags::ICANON, canonical);
        tcsetattr(&pty.slave, SetArg::TCSANOW, &modes)
    };
    let modes = |line, password| Some(LineModes { line, password });
    set(true, true)?;
    assert_eq!(line_modes(master), modes(true, false), "a shell's `read`");
    set(false, true)?;
    assert_eq!(line_modes(master), modes(true, true), "a password prompt");
    set(false, false)?;
    assert_eq!(
        line_modes(master),
        modes(false, false),
        "raw mode, as a TUI or a line editor runs"
    );
    let file = tempfile::tempfile()?;
    assert_eq!(line_modes(file.as_raw_fd()), None, "not a tty");
    assert_eq!(line_modes(-1), None);
    Ok(())
}

/// The test binary can read its own argv back from the kernel.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn process_argv_of_self_contains_the_test_binary() {
    let pid = i32::try_from(std::process::id()).expect("pid fits i32");
    let argv = process_argv(pid).expect("self argv is queryable");
    assert!(!argv.is_empty());
    // argv[0] is the test binary's path, whatever the harness chose.
    let own = std::env::args().next().expect("argv[0]");
    assert_eq!(argv[0], own);
}

#[test]
fn process_argv_of_impossible_pids_is_none() {
    assert_eq!(process_argv(0), None);
    assert_eq!(process_argv(-1), None);
    assert_eq!(process_argv(i32::MAX), None);
    assert_eq!(super::process_env(0, &["HOME"]), None);
    assert_eq!(super::process_env(-1, &["HOME"]), None);
    assert_eq!(super::process_env(i32::MAX, &["HOME"]), None);
}

#[test]
fn pick_env_keeps_only_named_variables_in_order() {
    let raw: &[u8] = b"SECRET=x\0B=2\0A=1\0A=shadowed\0NOEQ\0\0";
    let picked = super::pick_env(raw.split(|b| *b == 0), &["A", "B", "C"]);
    assert_eq!(
        picked,
        vec![
            ("A".to_owned(), "1".to_owned()),
            ("B".to_owned(), "2".to_owned())
        ]
    );
}

/// This process reads its own environment back from the kernel. The
/// values are compared, never printed.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn process_env_of_self_matches_std() {
    let pid = i32::try_from(std::process::id()).expect("pid fits i32");
    let env = super::process_env(pid, &["PATH"]).expect("own environment is readable");
    let expected = std::env::var("PATH").ok();
    assert!(
        env.first().map(|(_, value)| value.clone()) == expected,
        "PATH read back from the kernel differs from std::env"
    );
}

/// A child's own environment is read, not this process's. Linux only:
/// macOS hides the environment of platform binaries like `/bin/sh`
/// (it answers an empty list), which a third-party program is not.
#[cfg(target_os = "linux")]
#[test]
fn process_env_reads_the_childs_environment() {
    use std::io::BufRead as _;
    use std::process::Stdio;

    // Wait for `execve` to finish before reading `/proc/<pid>/environ`,
    // otherwise a fast parent can observe the post-fork, pre-exec snapshot.
    // After `ready` the shell blocks reading its stdin instead of exec'ing
    // again: a second `execve` (`exec sleep`, or dash's implicit tail exec)
    // leaves a window where `environ` reads back empty.
    let mut child = std::process::Command::new("/bin/sh")
        .args(["-c", "echo ready; read _"])
        .stdin(Stdio::piped())
        .env_clear()
        .env("HOME", "/nonexistent/home")
        .env("XDG_STATE_HOME", "/nonexistent/state")
        .env("OTHER", "kept-out")
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn child");
    let stdout = child.stdout.take().expect("piped stdout");
    let mut ready = String::new();
    std::io::BufReader::new(stdout)
        .read_line(&mut ready)
        .expect("read readiness line");
    assert_eq!(ready.trim(), "ready");
    let pid = i32::try_from(child.id()).expect("pid fits i32");
    let env = super::process_env(pid, &["XDG_STATE_HOME", "HOME", "UNSET"]);
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(
        env,
        Some(vec![
            ("XDG_STATE_HOME".to_owned(), "/nonexistent/state".to_owned()),
            ("HOME".to_owned(), "/nonexistent/home".to_owned()),
        ])
    );
}

#[test]
fn boot_ids_parse_as_uuids() {
    assert_eq!(
        super::parse_boot_id("01234567-89ab-cdef-0123-456789abcdef\n"),
        Some([
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab,
            0xcd, 0xef
        ])
    );
    assert_eq!(super::parse_boot_id("short"), None);
}

#[test]
fn a_variable_is_told_from_what_else_is_there() {
    let has = |entries: &[&[u8]]| super::has_env(entries.iter().copied());
    assert!(has(&[b"PATH=/bin"]) && has(&[b"stack=no", b"_=/bin/sh"]));
    assert!(!has(&[]) && !has(&[b"stack=no", b""]));
}
