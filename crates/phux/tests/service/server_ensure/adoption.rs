//! Service adoption: the init-system helper an ensure runs is bounded,
//! reaped on every exit path, and never takes a live coordinator with it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::*;

fn arm_fake_service(fixture: &Fixture, script: &str) -> PathBuf {
    let unit = if cfg!(target_os = "macos") {
        fixture
            .dir
            .path()
            .join("Library/LaunchAgents/com.phux.server.ensure.plist")
    } else {
        fixture.dir.path().join("systemd/user/phux-ensure.service")
    };
    std::fs::create_dir_all(unit.parent().expect("unit parent")).expect("unit dir");
    // No socket override: the isolated ensure profile supplies the default.
    std::fs::write(unit, "").expect("unit");
    let state = fixture.dir.path().join("phux-ensure");
    std::fs::write(state.join("service-adopt-pending"), "armed\n").expect("marker");
    let bin = fixture.dir.path().join("bin");
    std::fs::create_dir(&bin).expect("bin");
    for name in ["launchctl", "systemctl"] {
        crate::common::write_executable(bin.join(name), script);
    }
    bin
}

struct HelperPid(u32);

impl Drop for HelperPid {
    fn drop(&mut self) {
        if common::process_exists(self.0) {
            let pid = rustix::process::Pid::from_raw(i32::try_from(self.0).expect("pid"))
                .expect("nonzero");
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
        }
    }
}

fn await_helper(fixture: &Fixture) -> HelperPid {
    let deadline = Instant::now() + HANG_GUARD;
    loop {
        if let Ok(text) = std::fs::read_to_string(fixture.dir.path().join("helper.pid"))
            && let Ok(pid) = text.trim().parse()
        {
            return HelperPid(pid);
        }
        assert!(Instant::now() < deadline, "adoption helper did not start");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn assert_helper_cleaned_up(signal: Option<rustix::process::Signal>, script: &str) {
    let fixture = Fixture::new();
    let bin = arm_fake_service(&fixture, script);
    let child = fixture
        .command()
        .env("PATH", bin)
        .args(["server", "--ensure"])
        .spawn()
        .expect("ensure");
    let mut guard = common::ServerProcess::from_child(child, PathBuf::new());
    let helper = await_helper(&fixture);
    let started = Instant::now();
    if let Some(signal) = signal {
        let pid =
            rustix::process::Pid::from_raw(i32::try_from(guard.child_mut().id()).expect("pid"))
                .expect("nonzero");
        rustix::process::kill_process(pid, signal).expect("cancel ensure");
    }
    assert!(guard.wait_for_exit(HANG_GUARD).is_some());
    assert!(started.elapsed() < HANG_GUARD);
    assert_eq!(
        guard
            .child_mut()
            .try_wait()
            .expect("wait")
            .expect("exited")
            .code(),
        Some(1)
    );
    // The Rust one runs the helper itself and reaps it. In Blood that is done by
    // a program between them, which ends at the same time, so init reaps it.
    let is_blood = std::env::var_os("PHUX_TEST_CLI").is_some();
    let within = Duration::from_secs(if is_blood { 2 } else { 0 });
    assert!(
        common::eventually(within, || !common::process_exists(helper.0)),
        "ensure orphaned temporary helper {}",
        helper.0
    );
    assert!(!fixture.socket.exists());
}

#[test]
fn deadline_kills_and_reaps_the_adoption_helper() {
    assert_helper_cleaned_up(
        None,
        "#!/bin/sh\necho $$ > helper.pid\nexec /bin/sleep 60\n",
    );
}

#[test]
fn sigint_reaps_a_helper_that_closed_its_output_before_exiting() {
    // Exercise cancellation during waitid polling, rather than a pipe read.
    assert_helper_cleaned_up(
        Some(rustix::process::Signal::INT),
        "#!/bin/sh\nexec 2>/dev/null\necho $$ > helper.pid\nexec /bin/sleep 60\n",
    );
}

#[test]
fn cancellation_cleans_up_descendants_even_after_the_helper_leader_exits() {
    let fixture = Fixture::new();
    // The background descendant holds the captured stderr pipe open after the
    // shell exits. Cleanup must retain ownership of the leader until group kill.
    let bin = arm_fake_service(
        &fixture,
        "#!/bin/sh\n/bin/sleep 60 &\necho $! > descendant.pid\necho $$ > helper.pid\nexit 0\n",
    );
    let child = fixture
        .command()
        .env("PATH", bin)
        .args(["server", "--ensure"])
        .spawn()
        .expect("ensure");
    let mut guard = common::ServerProcess::from_child(child, PathBuf::new());
    let helper = await_helper(&fixture);
    let descendant = HelperPid(
        std::fs::read_to_string(fixture.dir.path().join("descendant.pid"))
            .expect("descendant pid")
            .trim()
            .parse()
            .expect("pid"),
    );
    common::terminate(guard.child_mut().id());
    assert!(guard.wait_for_exit(HANG_GUARD).is_some());
    assert!(!common::process_exists(helper.0));
    // An orphaned grandchild is reaped by init, not by the ensure process.
    assert!(common::eventually(HANG_GUARD, || {
        !common::process_exists(descendant.0)
    }));
}

#[test]
fn cancellation_preserves_a_coordinator_that_has_already_detached() {
    let mut fixture = Fixture::new();
    let bin = arm_fake_service(
        &fixture,
        "#!/bin/sh\n\"$PHUX_BIN\" server --daemonize --session adopted --exit-after-idle 30 </dev/null >/dev/null 2>&1 &\necho $$ > helper.pid\nexec /bin/sleep 60\n",
    );
    let child = fixture
        .command()
        .env("PATH", bin)
        .env("PHUX_BIN", crate::runner::phux_bin())
        .args(["server", "--ensure"])
        .spawn()
        .expect("ensure");
    let mut guard = common::ServerProcess::from_child(child, PathBuf::new());
    let helper = await_helper(&fixture);
    fixture.server.capture_pid();
    common::terminate(guard.child_mut().id());
    assert!(guard.wait_for_exit(HANG_GUARD).is_some());
    assert!(!common::process_exists(helper.0));
    UnixStream::connect(&fixture.socket).expect("detached coordinator survives cancellation");
    assert_eq!(fixture.status()["sessions"][0]["name"], "adopted");
    fixture.assert_cleaned_up();
}

#[test]
fn successful_service_helper_is_reaped_and_coordinator_survives() {
    let mut fixture = Fixture::new();
    let bin = arm_fake_service(
        &fixture,
        "#!/bin/sh\n\"$PHUX_BIN\" server --daemonize --session adopted --exit-after-idle 30 </dev/null >/dev/null 2>&1 &\necho $$ > helper.pid\nwhile ! \"$PHUX_BIN\" status --json >/dev/null 2>&1; do /bin/sleep 0.025; done\nexit 0\n",
    );
    let output = bounded_output(
        fixture
            .command()
            .env("PATH", bin)
            .env("PHUX_BIN", crate::runner::phux_bin())
            .args(["server", "--ensure"]),
    );
    let helper = await_helper(&fixture);
    assert_success(&output);
    fixture.server.capture_pid();
    assert!(!common::process_exists(helper.0));
    assert_eq!(fixture.status()["sessions"][0]["name"], "adopted");
    fixture.assert_cleaned_up();
}

/// The init system waits a while before it starts a server again that fell, and
/// one that others started meanwhile would not be its own.
#[test]
fn the_service_of_a_server_that_fell_starts_the_next_one() {
    let mut fixture = Fixture::new();
    let bin = arm_fake_service(
        &fixture,
        "#!/bin/sh\ncase \"$*\" in\n*show*) echo activating ;;\n*status*) exit 3 ;;\n\
         *restart*|*kickstart*) \"$PHUX_BIN\" server --daemonize --session served \
         --exit-after-idle 30 </dev/null >/dev/null 2>&1 &\n\
         while ! \"$PHUX_BIN\" status --json >/dev/null 2>&1; do /bin/sleep 0.025; done ;;\nesac\n",
    );
    let state = fixture.dir.path().join("phux-ensure");
    std::fs::remove_file(state.join("service-adopt-pending")).expect("no adoption");
    drop(UnixListener::bind(&fixture.socket).expect("a socket nobody listens at"));
    let output = bounded_output(
        fixture
            .command()
            .env("PATH", bin)
            .env("PHUX_BIN", crate::runner::phux_bin())
            .args(["server", "--ensure", "--no-seed"]),
    );
    assert_success(&output);
    fixture.server.capture_pid();
    assert_eq!(fixture.status()["sessions"][0]["name"], "served");
    fixture.assert_cleaned_up();
}

/// `phux service start` leaves the unit as it is. Where there is none, the
/// server starts as it does for any command.
#[test]
fn a_stopped_server_starts_through_its_unit_or_without_one() {
    let mut fixture = Fixture::new();
    let bin = arm_fake_service(
        &fixture,
        "#!/bin/sh\necho \"$*\" >> \"$HOME/tool-calls\"\ncase \"$*\" in\n*status*) exit 3 ;;\n\
         *' start '*|*kickstart*|*bootstrap*) \"$PHUX_BIN\" server --daemonize --session served \
         --exit-after-idle 30 </dev/null >/dev/null 2>&1 & ;;\nesac\n",
    );
    let state = fixture.dir.path().join("phux-ensure");
    std::fs::remove_file(state.join("service-adopt-pending")).expect("no adoption");
    let start = |fixture: &Fixture| {
        let mut start = fixture.command();
        start
            .env("PATH", &bin)
            .env("PHUX_BIN", crate::runner::phux_bin());
        bounded_output(start.args(["service", "start"]))
    };
    assert!(start(&fixture).status.success());
    fixture.server.capture_pid();
    assert_eq!(fixture.status()["sessions"][0]["name"], "served");
    let again = start(&fixture);
    assert!(again.status.success(), "{again:?}");
    assert!(String::from_utf8_lossy(&again.stdout).contains("a server runs"));
    let calls = std::fs::read_to_string(fixture.dir.path().join("tool-calls")).expect("calls");
    assert!(
        !calls.contains("restart") && !calls.contains("-k"),
        "{calls}"
    );
    fixture.assert_cleaned_up();

    let mut plain = Fixture::new();
    let started = bounded_output(plain.command().args(["service", "start"]));
    assert!(started.status.success(), "{started:?}");
    plain.server.capture_pid();
    plain.assert_cleaned_up();
}

/// One that holds its lock is there, though it does not answer.
#[test]
fn a_start_leaves_a_server_that_does_not_answer_yet() {
    let fixture = Fixture::new();
    let script = "#!/bin/sh\necho \"$*\" >> \"$HOME/tool-calls\"\n";
    let bin = arm_fake_service(&fixture, script);
    drop(std::os::unix::net::UnixListener::bind(&fixture.socket).expect("a silent socket"));
    let lock = std::fs::File::create(phux_config::socket::server_lock_path(&fixture.socket));
    let lock = lock.expect("the lock of the server");
    lock.lock().expect("held");
    let mut start = fixture.command();
    let said = bounded_output(start.env("PATH", bin).args(["service", "start"]));
    assert_eq!(said.status.code(), Some(1), "{said:?}");
    assert!(!fixture.dir.path().join("tool-calls").exists(), "{said:?}");
}

#[test]
fn live_ensure_sweeps_a_stale_adoption_marker() {
    let mut fixture = Fixture::new();
    assert_success(&fixture.ensure());
    let marker = fixture.dir.path().join("phux-ensure/service-adopt-pending");
    std::fs::write(&marker, "stale\n").expect("stale marker");
    assert_success(&fixture.ensure());
    assert!(!marker.exists());
    fixture.assert_cleaned_up();
}

#[test]
fn ensure_rejects_foreground_options_instead_of_ignoring_them() {
    let fixture = Fixture::new();
    for args in [
        vec!["--session", "other"],
        vec!["--listen", "127.0.0.1:0"],
        vec!["--quic", "127.0.0.1:0"],
        vec!["--webtransport", "127.0.0.1:0"],
        vec!["--connect", "127.0.0.1:1"],
        vec!["--hub"],
        vec!["--exit-after-idle", "1"],
        vec!["--daemonize"],
        vec!["--seed-command", "true"],
        vec!["--resume", "3"],
    ] {
        let output = bounded_output(fixture.command().args(["server", "--ensure"]).args(args));
        assert_eq!(output.status.code(), Some(2), "{output:?}");
    }
    assert!(!fixture.socket.exists());
}
