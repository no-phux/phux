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

/// The `phux-mcp` binary: `$PHUX_TEST_MCP_BIN`, else the one a workspace
/// build put beside `phux`.
pub fn mcp_bin() -> std::path::PathBuf {
    if let Some(path) = std::env::var_os("PHUX_TEST_MCP_BIN") {
        return path.into();
    }
    let built = Path::new(phux_bin()).with_file_name("phux-mcp");
    assert!(
        built.exists(),
        "{} is missing: build the workspace (`cargo nextest run --workspace`) or set PHUX_TEST_MCP_BIN",
        built.display()
    );
    built
}

pub fn manifest_dir() -> &'static Path {
    static DIR: OnceLock<String> = OnceLock::new();
    Path::new(DIR.get_or_init(|| {
        std::env::var("CARGO_MANIFEST_DIR")
            .expect("run under `cargo test` or `cargo nextest`, which export CARGO_MANIFEST_DIR")
    }))
}
