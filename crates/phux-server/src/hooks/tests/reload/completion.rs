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
