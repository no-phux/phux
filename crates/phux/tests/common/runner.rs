//! What the test runner tells this process about the build, read at run time.

#![allow(dead_code, reason = "not every test binary uses every lookup")]
#![allow(unreachable_pub, reason = "shared by sibling integration-test crates")]
#![allow(
    clippy::expect_used,
    reason = "a test outside a Cargo runner cannot proceed"
)]

use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The `phux` under test: `$PHUX_TEST_BIN`, such as one from a packed
/// archive, else the one built with the tests.
pub fn phux_bin() -> &'static str {
    static PHUX: OnceLock<String> = OnceLock::new();
    PHUX.get_or_init(|| {
        let phux = [
            "PHUX_TEST_BIN",
            "CARGO_BIN_EXE_phux",
            "NEXTEST_BIN_EXE_phux",
        ]
        .into_iter()
        .find_map(|key| std::env::var(key).ok())
        .expect("run under `cargo test` or `cargo nextest`, which export the phux binary path");
        with_server(phux.as_ref()).map_or(phux, |judged| {
            judged
                .into_os_string()
                .into_string()
                .expect("a UTF-8 target folder")
        })
    })
}

/// `$PHUX_TEST_SERVER` names a program to run wherever `phux server` would.
/// Then this is the same `phux` in a folder with that program beside it, which
/// is where a development build looks (`src/commands/server/stand_in.rs`).
/// The one that cargo built never has it, so no other run finds it there.
pub fn with_server(phux: &Path) -> Option<PathBuf> {
    static JUDGED: OnceLock<Option<PathBuf>> = OnceLock::new();
    let judged = JUDGED.get_or_init(|| {
        let server = std::env::var_os("PHUX_TEST_SERVER")?;
        let server = std::fs::canonicalize(server).expect("PHUX_TEST_SERVER names a program");
        Some(side_by_side(phux, &server).expect("put phux beside the server to judge"))
    });
    judged.clone()
}

fn put(file: &Path, at: &Path) -> std::io::Result<()> {
    if std::fs::hard_link(file, at).is_err() {
        std::fs::copy(file, at)?;
    }
    Ok(())
}

fn side_by_side(phux: &Path, server: &Path) -> std::io::Result<PathBuf> {
    let parent = phux.with_file_name("judged");
    std::fs::create_dir_all(&parent)?;
    // One folder for each pair, for all the processes of a run.
    let mut pair = std::hash::DefaultHasher::new();
    for file in [phux, server] {
        let is = file.metadata()?;
        (file, is.len(), is.modified()?).hash(&mut pair);
    }
    let dir = parent.join(format!("{:x}", pair.finish()));
    if !dir.exists() {
        let new = tempfile::tempdir_in(&parent)?;
        // In a folder of this name, and not by a link to another one, the program
        // knows that it is a development build, and keeps its files where this
        // `phux` looks for them.
        let pair = new.path().join("target");
        std::fs::create_dir(&pair)?;
        std::fs::hard_link(phux, pair.join("phux"))?;
        put(server, &pair.join("phux-test-server"))?;
        // The server looks for the edge in its own folder.
        let edge = server.with_file_name("phux-edge");
        if edge.exists() {
            put(&edge.canonicalize()?, &pair.join("phux-edge"))?;
        }
        // Another process may have been first.
        if let Err(why) = std::fs::rename(new.path(), &dir)
            && !dir.exists()
        {
            return Err(why);
        }
    }
    Ok(dir.join("target/phux"))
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
