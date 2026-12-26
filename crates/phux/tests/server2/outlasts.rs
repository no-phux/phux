//! What a server and what it showed come through.

use std::error::Error;
use std::path::Path;

use crate::cli::{phux, shows, with};
use crate::person::configure;
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn Error>>;

/// What it kept is shown above what the shell writes now, if a person asked
/// for that: `[restore] scrollback`.
#[test]
fn kept_lines_are_back_after_a_crash() -> Tested {
    let home = tempfile::tempdir()?;
    let keeps = "[defaults]\nshell = \"/bin/sh\"\n[restore]\nscrollback = 100\n";
    configure(home.path(), keeps)?;
    let mut server = Server::at(home);
    phux(&server, &["new", "--json", "-s", "work"]).ok();
    phux(
        &server,
        &["send-keys", "work", "echo $((40+2))end", "Enter"],
    )
    .ok();
    shows(&server, "work", "42end");
    until("it is on the disk", || {
        holds(server.home.path(), b"42end").then_some(())
    });
    server.crash();
    phux(&server, &["restore"]).ok();
    until("what was there before", || {
        let shown = phux(&server, &["snapshot", "--scrollback", "work"]).out;
        shown.contains("42end").then_some(())
    });
    Ok(())
}

/// Whether a file beneath `dir` has these bytes.
fn holds(dir: &Path, bytes: &[u8]) -> bool {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).any(|path| {
        if path.is_dir() {
            return holds(&path, bytes);
        }
        let there = std::fs::read(&path).unwrap_or_default();
        there.windows(bytes.len()).any(|some| some == bytes)
    })
}

#[test]
fn a_hang_up_ends_no_server() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let pid = || phux(&server, &["status", "--json"]).json()["pid"].clone();
    let before = pid();
    server.hang_up();
    phux(&server, &["send-keys", &at, "still", "Enter"]).ok();
    shows(&server, &at, "still\nstill");
    assert_eq!(pid(), before);
}
