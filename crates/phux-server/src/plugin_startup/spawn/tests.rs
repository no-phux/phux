use std::sync::Arc;

use tokio::sync::Notify;

use super::spawn_child;
use crate::plugin_startup::StartupSpec;

fn spec(dir: &tempfile::TempDir, command: &[&str]) -> StartupSpec {
    StartupSpec {
        plugin_id: "plug".to_owned(),
        plugin_name: "Plug".to_owned(),
        plugin_version: "0.1.0".to_owned(),
        startup_id: "web".to_owned(),
        command: command.iter().map(|arg| (*arg).to_owned()).collect(),
        plugin_root: dir.path().to_path_buf(),
        manifest_hash: 1,
    }
}

/// Spawn `spec` on a fresh `LocalSet`, then run `then` on the result.
fn spawn_on_local(
    spec: &StartupSpec,
    dir: &tempfile::TempDir,
    then: impl AsyncFnOnce(std::io::Result<super::GroupChild>),
) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&rt, async {
        let notify = Arc::new(Notify::new());
        let socket = std::path::Path::new("/tmp/phux-test.sock");
        then(spawn_child(spec, socket, dir.path(), &notify)).await;
    });
}

/// The `/proc/<pid>/stat` state letter, empty when unreadable.
#[cfg(target_os = "linux")]
fn proc_state(pid: impl std::fmt::Display) -> String {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap_or("")
        .to_owned()
}

#[cfg(target_os = "linux")]
#[test]
fn pdeathsig_treats_pid_one_and_a_subreaper_as_distinct_from_init() {
    assert!(
        !super::parent_died_before_pdeathsig(1, 1),
        "a pid-1 parent is still alive when getppid is 1"
    );
    assert!(
        !super::parent_died_before_pdeathsig(42, 42),
        "the captured parent is still alive"
    );
    assert!(
        super::parent_died_before_pdeathsig(42, 1),
        "reparenting to init means the parent died"
    );
    assert!(
        super::parent_died_before_pdeathsig(42, 7),
        "a subreaper is not pid 1, and is still not the captured parent"
    );
}

/// Runs the real `pre_exec` check with this process as pid 1. `unshare`
/// is skipped only when the capability is missing.
#[cfg(target_os = "linux")]
#[test]
fn pdeathsig_does_not_signal_a_child_of_pid_one() {
    if std::env::var_os("PHUX_PDEATHSIG_PID1").is_none() {
        let exe = std::env::current_exe().unwrap();
        let output = match std::process::Command::new("unshare")
            .args(["-Urpf", "--mount-proc"])
            .env("PHUX_PDEATHSIG_PID1", "1")
            .arg(&exe)
            .args([
                "plugin_startup::spawn::tests::pdeathsig_does_not_signal_a_child_of_pid_one",
                "--exact",
                "--nocapture",
            ])
            .output()
        {
            Ok(output) => output,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skip: unshare is not installed; cannot enter a pid namespace");
                return;
            }
            Err(err) => panic!("unshare failed to spawn: {err}"),
        };
        if output.status.success() {
            return;
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        if stderr.contains("Operation not permitted")
            || stderr.contains("Permission denied")
            || stderr.contains("Invalid argument")
        {
            eprintln!("skip: unshare cannot enter a pid namespace: {stderr}");
            return;
        }
        panic!("pid-1 pdeathsig child failed\nstdout:\n{stdout}\nstderr:\n{stderr}");
    }
    assert_eq!(
        std::process::id(),
        1,
        "unshare -Urpf should make this process pid 1"
    );
    let dir = tempfile::tempdir().unwrap();
    let spec = spec(&dir, &["/bin/sleep", "30"]);
    spawn_on_local(&spec, &dir, async |spawned| {
        let child = spawned.unwrap();
        let pid = child.pid().expect("child pid");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut state = String::new();
        while std::time::Instant::now() < deadline {
            state = proc_state(pid);
            if state == "S" || state == "Z" {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(
            state, "S",
            "a child of pid 1 must still be sleeping; stat state {state:?} (Z means the pdeathsig race check killed it)"
        );
        drop(child);
    });
}

#[test]
fn drop_of_a_reaped_leader_does_not_kill_the_group() {
    let dir = tempfile::tempdir().unwrap();
    let grand_path = dir.path().join("grand");
    let script = format!(
        "sleep 1000 & echo $! > '{}'; exit 0\n",
        grand_path.display()
    );
    let spec = spec(&dir, &["/bin/sh", "-c", &script]);
    spawn_on_local(&spec, &dir, async |spawned| {
        let mut child = spawned.unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut grand = None;
        while std::time::Instant::now() < deadline && grand.is_none() {
            grand = std::fs::read_to_string(&grand_path)
                .ok()
                .and_then(|text| text.trim().parse::<i32>().ok());
            tokio::task::yield_now().await;
        }
        let grand = grand.expect("grandchild pid");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline && !child.poll_reaped() {
            tokio::task::yield_now().await;
        }
        assert!(child.poll_reaped(), "the leader should have exited");
        drop(child);
        // `kill(pid, 0)` is true for a zombie, so a killpg'd grandchild
        // still looks alive until it is reaped. On Linux the state byte
        // distinguishes them immediately.
        #[cfg(target_os = "linux")]
        {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let state = proc_state(grand);
            assert_eq!(state, "S", "dropping a reaped leader must not killpg");
        }
        #[cfg(not(target_os = "linux"))]
        {
            std::thread::sleep(std::time::Duration::from_millis(300));
            assert!(
                crate::plugin_startup::reap::process_exists(grand),
                "dropping a reaped leader must not killpg"
            );
        }
        // SAFETY: `kill` has no memory-safety preconditions. `grand` is
        // the test's own sleeping grandchild, just checked to be alive.
        unsafe { libc::kill(grand, libc::SIGKILL) };
    });
}
