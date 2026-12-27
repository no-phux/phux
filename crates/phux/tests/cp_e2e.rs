//! `phux cp` exercised as a real CLI process on disposable servers.
//! The `#[ignore]`d cases run in `just e2e`.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests"
)]
mod common;
#[path = "common/runner.rs"]
mod runner;

#[test]
fn malformed_cp_arguments_do_not_connect() {
    let socket = "/nonexistent/cp-test/phux2.sock";
    for args in [
        vec!["--timeout", "0", "/etc/hostname", "box:"],
        vec!["--timeout", "3601", "/etc/hostname", "box:"],
        vec!["relative", "box:"],
        vec!["mini:relative", "box:"],
        vec!["/etc/hostname", "box:/tmp/out"],
        vec!["/etc/hostname", "/tmp/out"],
        vec!["--bogus", "/etc/hostname", "box:"],
    ] {
        let out = common::reject_before_connect("cp", &args, &[]);
        assert!(out.stdout.is_empty());
    }
    let out = common::phux_cmd(runner::phux_bin())
        .args(["--socket", socket, "cp", "--json", "relative", "box:"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("usage_error"), "{err}");
}
