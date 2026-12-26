//! What the test runner tells this process about the build, read at run time.

#![allow(dead_code, reason = "not every test binary uses every lookup")]
#![allow(unreachable_pub, reason = "shared by sibling integration-test crates")]
#![allow(
    clippy::expect_used,
    reason = "a test outside a Cargo runner cannot proceed"
)]

use std::path::Path;
use std::sync::OnceLock;

/// The `phux` under test: `$PHUX_TEST_BIN`, such as one from a packed
/// archive, else the one built with the tests.
pub fn phux_bin() -> &'static str {
    static PHUX: OnceLock<String> = OnceLock::new();
    PHUX.get_or_init(|| {
        [
            "PHUX_TEST_BIN",
            "CARGO_BIN_EXE_phux",
            "NEXTEST_BIN_EXE_phux",
        ]
        .into_iter()
        .find_map(|key| std::env::var(key).ok())
        .expect("run under `cargo test` or `cargo nextest`, which export the phux binary path")
    })
}

/// `phux mcp`, the tool server, of the `phux` under test.
pub fn mcp() -> std::process::Command {
    let mut command = std::process::Command::new(phux_bin());
    command.arg("mcp");
    command
}

pub fn manifest_dir() -> &'static Path {
    static DIR: OnceLock<String> = OnceLock::new();
    Path::new(DIR.get_or_init(|| {
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("run under `cargo test` or `cargo nextest`, which export CARGO_MANIFEST_DIR")
    }))
}
