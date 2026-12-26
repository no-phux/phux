//! An upgrade in place loses nothing that a program writes or is told.

use crate::common::{ServerGuard, write_executable};
use crate::crossing::{Crossing, asks, counts, listens, nothing_is_lost};

#[test]
#[ignore = "spawns a real phux server + performs real in-place re-execs; run via `just e2e`."]
fn programs_lose_nothing_over_ten_upgrades() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("phux");
    std::fs::create_dir(&config).expect("config directory");
    let keeps = "[defaults]\nshell = \"/bin/sh\"\nhistory-bytes = 67108864\n";
    std::fs::write(config.join("config.toml"), keeps).expect("config");
    let program = |name: &str, text: String| {
        let path = dir.path().join(name);
        write_executable(&path, format!("#!/usr/bin/env bash\n{text}\n"));
        path
    };
    let server = ServerGuard::builder("crossing")
        .seed_command(counts(dir.path()))
        .env("XDG_CONFIG_HOME", dir.path())
        .start();
    let typed = format!(
        "@{}",
        server.spawn_pane(&program("listens", listens(dir.path())))
    );
    server.spawn_pane(&program("asks", asks(dir.path())));
    let types = |text: &str| {
        let args = if text.contains('\n') {
            vec!["paste", "--submit", &typed, text]
        } else {
            vec!["send-keys", &typed, text, "Space", "Enter"]
        };
        server.run(&args).0 == 0
    };
    let crossing = Crossing {
        upgrade: &|| server.upgrade(),
        rows: &|| server.success(&["snapshot", "work", "--scrollback"]),
        types: &types,
    };
    nothing_is_lost(&crossing, dir.path());
}
