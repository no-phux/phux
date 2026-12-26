//! Stop grace begins only after both grandchildren have armed their traps.

use std::time::Duration;

use phux_server_testkit::run_local;
use tempfile::TempDir;
use tokio::time::Instant;

use super::{Running, alive, catalog, dir, sh, spec, wait_file, wait_pid};

/// Two leaders exit on `SIGTERM` immediately. The grandchild of one handles
/// `SIGTERM` and must be allowed to finish; the other's ignores it, as two
/// more leaders do, and all three are killed once the one deadline that
/// they share has passed.
#[test]
fn a_stop_gives_all_sidecars_one_grace_and_their_grandchildren_too() {
    let _timing = phux_server_testkit::EnvGuard::lock();
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let honor = dir(tmp.path(), "honor");
        let ignore = dir(tmp.path(), "ignore");
        let grandchild = |trap: &str| {
            format!("trap 'exit 0' TERM\n{trap} &\necho $! > grand\necho $$ > leader\nwait\n")
        };
        let honor_cmd = sh(
            &honor,
            &grandchild(
                "(trap 'sleep 1; touch done; exit 0' TERM; touch ready; while :; do :; done)",
            ),
        );
        let ignore_cmd = sh(
            &ignore,
            &grandchild("(trap '' TERM; touch ready; sleep 1000)"),
        );
        let stubborn = ["a", "b"].map(|name| dir(tmp.path(), name));
        let stubborn_cmd =
            |at: usize| sh(&stubborn[at], "trap '' TERM\necho $$ > pid\nsleep 1000\n");
        let server = Running::boot(
            catalog(vec![
                spec(&honor, "plug.honor", honor_cmd, 1),
                spec(&ignore, "plug.ignore", ignore_cmd, 2),
                spec(&stubborn[0], "plug.a", stubborn_cmd(0), 3),
                spec(&stubborn[1], "plug.b", stubborn_cmd(1), 4),
            ]),
            None,
            None,
        );
        wait_file(&honor.join("grand")).await;
        wait_file(&ignore.join("grand")).await;
        // The parent publishes PIDs before the children have armed their traps.
        wait_file(&honor.join("ready")).await;
        wait_file(&ignore.join("ready")).await;
        let ignore_grand = wait_pid(&ignore.join("grand")).await;
        let mut deaf = vec![ignore_grand];
        for root in &stubborn {
            deaf.push(wait_pid(&root.join("pid")).await);
        }
        let started = Instant::now();
        let stop = tokio::task::spawn_local(server.stop());
        // The grandchild that honors it needs a real second.
        wait_file(&honor.join("done")).await;
        assert!(
            deaf.iter().all(|pid| alive(*pid)),
            "killed inside the grace, after {:?}",
            started.elapsed()
        );
        // One grace ends it for all of them, and the server with it.
        // Only what is left of it: a busy machine has used up some already.
        phux_server_testkit::skip(Duration::from_secs(5).saturating_sub(started.elapsed())).await;
        stop.await.unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(9),
            "more than one grace: {:?}",
            started.elapsed()
        );
        assert!(deaf.iter().all(|pid| !alive(*pid)), "{deaf:?}");
    });
}
