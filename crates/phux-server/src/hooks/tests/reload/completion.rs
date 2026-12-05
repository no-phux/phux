use super::*;

async fn wait_completed(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let completed = std::fs::read_to_string(path).is_ok_and(|text| {
            text.lines().any(|line| {
                serde_json::from_str::<phux_plugin::run_log::RunRecord>(line)
                    .is_ok_and(|record| record.succeeded())
            })
        });
        if completed {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "hook never completed: {}",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn recorded_pid(path: &Path) -> i32 {
    std::fs::read_to_string(path)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

fn gone_or_zombie(pid: i32) -> bool {
    use nix::{errno::Errno, sys::signal::kill, unistd::Pid};
    if matches!(kill(Pid::from_raw(pid), None), Err(Errno::ESRCH)) {
        return true;
    }
    // An orphan zombie may await init's reap on CI. It cannot do work. Only
    // inspect the recorded descendant; never signal a possibly reused PID.
    let output = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .starts_with('Z')
        || matches!(kill(Pid::from_raw(pid), None), Err(Errno::ESRCH))
}

#[test]
fn completed_leaders_retire_background_descendants_before_replacement_and_disable() {
    crate::test_support::block_on_local(async {
        for disable in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let log = tmp.path().join("plugin-runs.jsonl");
            let script = "echo $$ > leader.pid; /bin/sh -c 'touch child.started; /bin/sleep 1; touch stale' & echo $! > descendant.pid; until [ -f child.started ]; do /bin/sleep 0.01; done";
            let owner = spawn_hook_dispatcher(
                catalog(tmp.path(), "background", script),
                None,
                Some(log.clone()),
            );
            let mut foreign = tokio::process::Command::new("/bin/sleep")
                .arg("30")
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            let foreign_pid = foreign.id().unwrap();
            owner.fire(HookEvent::new(PANE_EXIT, []));
            wait_completed(&log).await;
            let leader = recorded_pid(&tmp.path().join("leader.pid"));
            let descendant = recorded_pid(&tmp.path().join("descendant.pid"));
            assert_ne!(leader, descendant);
            assert!(
                gone_or_zombie(leader),
                "completed leader {leader} still works"
            );
            assert!(
                gone_or_zombie(descendant),
                "background descendant {descendant} still works"
            );
            let replacement = if disable {
                HookCatalog::default()
            } else {
                catalog(tmp.path(), "new", "touch new.done")
            };
            owner.replace(replacement, tmp.path()).await;
            owner.fire(HookEvent::new(PANE_EXIT, []));
            tokio::time::sleep(Duration::from_millis(1200)).await;
            assert!(!tmp.path().join("stale").exists());
            assert_eq!(tmp.path().join("new.done").exists(), !disable);
            assert_eq!(foreign.id(), Some(foreign_pid));
            assert!(
                foreign.try_wait().unwrap().is_none(),
                "foreign child must survive"
            );
            foreign.start_kill().unwrap();
            foreign.wait().await.unwrap();
            owner.replace(HookCatalog::default(), tmp.path()).await;
        }
    });
}
