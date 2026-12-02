//! A harness-spawned TUI must not paint the "newer phux is available" toast,
//! even when the state dir already caches a newer release.

use crate::common;

use std::time::{Duration, Instant};

use portable_pty::CommandBuilder;

const SESSION: &str = "work";
const DEADLINE: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(100);
const UPDATE_POLL_WINDOW: Duration = Duration::from_secs(8);
/// A version no real release uses, so a painted toast can only be this stub.
const STUB_LATEST: &str = "v9.9.9";

/// Plant a completed onboarding file and a fresh update-check cache that
/// names [`STUB_LATEST`], then point the attach at that state dir.
fn plant_stubbed_release(config: &std::path::Path, command: &mut CommandBuilder) {
    let state_root = config.join("state");
    let phux_state = state_root.join("phux");
    std::fs::create_dir_all(&phux_state).expect("state dir");
    std::fs::write(
        phux_state.join("onboarding.json"),
        r#"{"version":1,"stage":"complete"}"#,
    )
    .expect("preseed completed onboarding state");
    let checked_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // Same string `phux-tui` bakes in as the running version.
    let version = env!("CARGO_PKG_VERSION");
    let cache = serde_json::json!({
        "checked_at": checked_at,
        "current": version,
        "available": {
            "current": version,
            "latest": STUB_LATEST,
            "command": "phux update",
        },
        "notified": null,
    });
    std::fs::write(phux_state.join("update-check.json"), cache.to_string()).expect("cache");
    command.env("PHUX_PROFILE", "default");
    command.env("XDG_STATE_HOME", &state_root);
}

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn harness_attach_hides_a_stubbed_newer_release() {
    let server = common::ServerGuard::builder("update-notice")
        .env("SHELL", "/bin/sh")
        .start();
    let mut client =
        common::PtyAttach::start_with(&server.socket, &[SESSION], (120, 40), plant_stubbed_release);
    client.await_painted(&["Sessions"], DEADLINE);

    // The bar polls the cache once a second for this long. The stub is
    // already on disk, so the first tick would paint it if the opt-out
    // failed to suppress a cached notice.
    let deadline = Instant::now() + UPDATE_POLL_WINDOW;
    loop {
        let painted = client.painted();
        assert!(
            !painted.contains(STUB_LATEST),
            "update notice painted under the harness:\n{painted}"
        );
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(POLL);
    }

    client.send(b"echo STILL-$((4+4))\r");
    client.await_painted(&["STILL-8"], DEADLINE);
    assert!(client.is_running());
}
