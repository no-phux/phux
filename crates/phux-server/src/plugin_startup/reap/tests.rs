use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};

use super::*;

fn sleep_group_command() -> std::process::Command {
    let mut cmd = std::process::Command::new("sleep");
    cmd.arg("1000");
    cmd.process_group(0);
    cmd
}

fn sleep_group() -> std::process::Child {
    sleep_group_command().spawn().expect("spawn sleep")
}

fn async_sleep_group() -> tokio::process::Child {
    tokio::process::Command::from(sleep_group_command())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn sleep")
}

fn group_of(pid: u32) -> i32 {
    // SAFETY: `pid` is a child this test just spawned.
    let group = unsafe { libc::getpgid(i32::try_from(pid).unwrap_or(0)) };
    assert!(group > 1, "sleep should lead a group");
    group
}

/// The sidecar pidfile path under `dir`, its parent created.
fn pidfile(dir: &tempfile::TempDir) -> std::path::PathBuf {
    let path = dir.path().join("plugin-startup/plug/web.pid");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    path
}

/// A record with no owning server (`write_pidfile` would record this test,
/// and the reap would skip a sidecar whose server is still alive).
fn orphan(leader: i32, group: i32, start_time: String) -> PidRecord {
    PidRecord {
        pid: leader,
        pgid: group,
        start_time,
        server_pid: 0,
        server_start_time: String::new(),
        boot_id: String::new(),
    }
}

/// Write `record` at the pidfile and run one reap pass over `dir`.
fn reap_with(dir: &tempfile::TempDir, record: &PidRecord) -> std::path::PathBuf {
    let path = pidfile(dir);
    std::fs::write(&path, serde_json::to_vec(record).unwrap()).unwrap();
    reap(dir);
    path
}

fn reap(dir: &tempfile::TempDir) {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(reap_orphans(dir.path()));
}

async fn assert_reaps_child(
    dir: &tempfile::TempDir,
    path: &std::path::Path,
    child: &mut tokio::process::Child,
) {
    // Act as the fixture's init: otherwise our own unreaped zombie keeps
    // the group present through both production grace periods.
    let ((), status) = tokio::join!(
        reap_orphans(dir.path()),
        tokio::time::timeout(Duration::from_secs(10), child.wait()),
    );
    let status = status
        .expect("sidecar did not exit")
        .expect("wait for sidecar");
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    assert!(!path.exists(), "reap should remove the pidfile");
}

#[test]
fn reap_refuses_a_start_time_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = sleep_group();
    let pid = child.id().cast_signed();
    let group = group_of(child.id());
    let real = process_start_time(pid).expect("start time");
    reap_with(&dir, &orphan(pid, group, format!("mismatch-{real}")));
    assert!(
        process_exists(pid),
        "a mismatched start time must not be killed"
    );
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn reap_refuses_when_the_leader_is_dead_even_if_the_group_id_is_live() {
    let dir = tempfile::tempdir().unwrap();
    let mut innocent = sleep_group();
    let innocent_group = group_of(innocent.id());
    let mut leader = std::process::Command::new("true").spawn().unwrap();
    let leader_pid = leader.id().cast_signed();
    leader.wait().unwrap();
    assert!(!process_exists(leader_pid));
    reap_with(&dir, &orphan(leader_pid, innocent_group, "1".to_owned()));
    assert!(
        process_exists(innocent.id().cast_signed()),
        "a dead leader must not take a live group with it"
    );
    let _ = innocent.kill();
    let _ = innocent.wait();
}

#[tokio::test]
async fn reap_kills_when_the_leader_and_start_time_match() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = async_sleep_group();
    let id = child.id().expect("sidecar pid");
    let pid = id.cast_signed();
    let group = group_of(id);
    let start = process_start_time(pid).expect("start time");
    let path = pidfile(&dir);
    std::fs::write(
        &path,
        serde_json::to_vec(&orphan(pid, group, start)).unwrap(),
    )
    .unwrap();
    assert_reaps_child(&dir, &path, &mut child).await;
}

#[tokio::test]
async fn reap_skips_while_the_owning_server_is_alive() {
    let dir = tempfile::tempdir().unwrap();
    let mut sidecar = async_sleep_group();
    let id = sidecar.id().expect("sidecar pid");
    let pid = id.cast_signed();
    let group = group_of(id);
    let path = pidfile(&dir);
    write_pidfile(&path, pid, group).unwrap();
    let record: PidRecord = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    // SAFETY: `getpid` only reads this process's pid.
    let self_pid = unsafe { libc::getpid() };
    assert_eq!(record.server_pid, self_pid);
    assert_eq!(
        record.server_start_time,
        process_start_time(self_pid).expect("server start")
    );
    reap_orphans(dir.path()).await;
    assert!(
        sidecar.try_wait().unwrap().is_none(),
        "a second start must not reap a sidecar whose server is alive"
    );

    let mut owner = sleep_group();
    let owner_pid = owner.id().cast_signed();
    let owner_start = process_start_time(owner_pid).expect("owner start");
    // SAFETY: `kill` has no memory-safety preconditions. `owner_pid` is
    // this test's unreaped child, so the pid cannot have been reused.
    unsafe { libc::kill(owner_pid, libc::SIGKILL) };
    owner.wait().unwrap();
    assert!(!process_exists(owner_pid));
    let dead_owner = PidRecord {
        server_pid: owner_pid,
        server_start_time: owner_start,
        ..record
    };
    std::fs::write(&path, serde_json::to_vec(&dead_owner).unwrap()).unwrap();
    assert_reaps_child(&dir, &path, &mut sidecar).await;
}

#[test]
fn reap_kills_a_grandchild_after_the_leader_exits() {
    let dir = tempfile::tempdir().unwrap();
    let leader_path = dir.path().join("leader");
    let grand_path = dir.path().join("grand");
    let script = format!(
        "echo $$ > '{}'; sleep 1000 & echo $! > '{}'; wait\n",
        leader_path.display(),
        grand_path.display()
    );
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.arg("-c").arg(&script);
    cmd.process_group(0);
    let mut leader = cmd.spawn().expect("spawn leader");
    let deadline = Instant::now() + Duration::from_secs(5);
    // `>` creates the file before `echo` writes it: wait for the pid itself.
    let written = |path: &std::path::Path| {
        std::fs::read_to_string(path).is_ok_and(|text| !text.trim().is_empty())
    };
    while Instant::now() < deadline && !written(&grand_path) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let leader_pid: i32 = std::fs::read_to_string(&leader_path)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(leader_pid, leader.id().cast_signed());
    let start = process_start_time(leader_pid).expect("leader start");
    let group = group_of(leader.id());
    assert_eq!(group, leader_pid, "the shell should lead its group");
    let grand: i32 = std::fs::read_to_string(&grand_path)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let grand_start = process_start_time(grand).expect("grandchild start");
    assert!(
        start_is_not_before(&grand_start, &start),
        "grandchild start {grand_start} should be after leader start {start}"
    );
    // SAFETY: `kill` has no memory-safety preconditions. `leader_pid` is
    // this test's unreaped child, so the pid cannot have been reused.
    unsafe { libc::kill(leader_pid, libc::SIGKILL) };
    leader.wait().unwrap();
    assert!(!process_exists(leader_pid));
    assert!(
        process_exists(grand),
        "grandchild should outlive the leader"
    );
    reap_with(&dir, &orphan(leader_pid, group, start));
    assert!(
        !process_exists(grand),
        "a dead leader's later group member is reaped"
    );
}

#[test]
fn reap_refuses_a_live_leader_whose_pgid_is_not_its_pid() {
    let dir = tempfile::tempdir().unwrap();
    let mut leader = sleep_group();
    let leader_pid = leader.id().cast_signed();
    let start = process_start_time(leader_pid).expect("leader start");
    let mut innocent = sleep_group();
    let innocent_group = group_of(innocent.id());
    assert_ne!(innocent_group, leader_pid);
    reap_with(&dir, &orphan(leader_pid, innocent_group, start));
    assert!(
        innocent.try_wait().unwrap().is_none(),
        "a pidfile whose pgid is not the leader must not signal that group"
    );
    assert!(leader.try_wait().unwrap().is_none());
    let _ = leader.kill();
    let _ = leader.wait();
    let _ = innocent.kill();
    let _ = innocent.wait();
}

#[test]
fn reap_skips_when_the_owner_start_time_is_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    let mut sidecar = sleep_group();
    let pid = sidecar.id().cast_signed();
    let group = group_of(sidecar.id());
    let start = process_start_time(pid).expect("start");
    // SAFETY: the test process is the recorded owner.
    let server_pid = unsafe { libc::getpid() };
    let record = PidRecord {
        server_pid,
        boot_id: current_boot_id().unwrap_or_default(),
        ..orphan(pid, group, start)
    };
    reap_with(&dir, &record);
    assert!(
        sidecar.try_wait().unwrap().is_none(),
        "an unreadable owner start time must fail toward alive"
    );
    let _ = sidecar.kill();
    let _ = sidecar.wait();
}

#[test]
fn reap_does_not_kill_a_pidfile_from_another_boot() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = sleep_group();
    let pid = child.id().cast_signed();
    let group = group_of(child.id());
    let start = process_start_time(pid).expect("start");
    let record = PidRecord {
        boot_id: "not-this-boot".to_owned(),
        ..orphan(pid, group, start)
    };
    let path = reap_with(&dir, &record);
    assert!(
        child.try_wait().unwrap().is_none(),
        "a pidfile from another boot must not be signaled"
    );
    assert!(!path.exists(), "a stale boot pidfile is removed");
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn frozen_pidfile() {
    phux_frozen::json::<PidRecord>("plugin-pidfile").check();
}

#[test]
fn write_pidfile_is_owner_only_over_a_stale_temp() {
    use std::os::unix::fs::PermissionsExt as _;
    let Ok(dir) = tempfile::tempdir() else {
        panic!("tempdir");
    };
    let path = pidfile(&dir);
    // A server killed mid-write leaves its temp file, here world-readable.
    let tmp = path.with_extension("pid.tmp");
    assert!(std::fs::write(&tmp, b"torn").is_ok());
    let loose = std::fs::Permissions::from_mode(0o644);
    assert!(std::fs::set_permissions(&tmp, loose).is_ok());
    // SAFETY: `getpid` and `getpgrp` only read this process's ids.
    let (pid, group) = unsafe { (libc::getpid(), libc::getpgrp()) };
    assert!(write_pidfile(&path, pid, group).is_ok());
    let mode = std::fs::metadata(&path).map(|meta| meta.permissions().mode());
    assert_eq!(mode.ok().map(|mode| mode & 0o777), Some(0o600));
}
