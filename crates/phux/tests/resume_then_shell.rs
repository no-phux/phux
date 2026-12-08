//! A resumed OSC 7577 command runs, then the pane's shell in its directory.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "test fixture assertions")]

#[path = "common/runner.rs"]
mod runner;

#[path = "common/ambient.rs"]
mod common;

#[test]
fn the_shell_starts_in_the_same_directory_when_the_program_exits() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let result = common::phux_cmd(crate::runner::phux_bin())
        .args(["resume-then-shell", "3", "/bin/sh", "-c", "echo shell; pwd"])
        .args([
            "/bin/sh",
            "-c",
            "echo program \"$@\"; exit 7",
            "sh",
            "--",
            "-l",
        ])
        .current_dir(&dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        format!("program -- -l\nshell\n{}\n", dir.display())
    );
}
