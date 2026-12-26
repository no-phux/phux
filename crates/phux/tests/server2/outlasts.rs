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
    // A file has another name until it is whole, and a crash before that
    // leaves what was kept before it.
    let kept = server.home.path().join("two/scrollback");
    until("it is kept", || {
        let files = std::fs::read_dir(&kept).ok()?.flatten();
        let mut whole = files
            .map(|file| file.path())
            .filter(|file| file.extension().is_none());
        whole.any(|file| has(&file, b"42end")).then_some(())
    });
    server.crash();
    phux(&server, &["restore"]).ok();
    until("what was there before", || {
        let shown = phux(&server, &["snapshot", "--scrollback", "work"]).out;
        shown.contains("42end").then_some(())
    });
    Ok(())
}

/// A session, a program or a pane that the person named leaves nothing on the
/// disk, and neither does one that is gone.
#[test]
fn what_is_not_to_be_kept_is_not_on_the_disk() -> Tested {
    let home = tempfile::tempdir()?;
    let keeps = "[defaults]\nshell = \"/bin/sh\"\n[restore]\nscrollback = 100\n\
                 scrollback-exclude = [\"secrets\", \"cat\", \"hidden\"]\n";
    configure(home.path(), keeps)?;
    let server = Server::at(home);
    let has = |bytes: &[u8]| holds(server.home.path(), bytes);
    let secret = with(&server, "secrets", &["/bin/sh"]);
    let cat = with(&server, "db", &["/bin/cat"]);
    let gone = with(&server, "gone", &["/bin/sh"]);
    let kept = with(&server, "work", &["/bin/sh"]);
    for (at, n) in [(&secret, 1), (&cat, 2), (&gone, 3), (&kept, 4)] {
        let line = format!("echo mark$((10+{n}))");
        phux(&server, &["send-keys", at, &line, "Enter"]).ok();
    }
    until("it is on the disk", || {
        (has(b"mark13") && has(b"mark14")).then_some(())
    });
    assert!(!has(b"mark11") && !has(b"mark$((10+2))"));
    phux(&server, &["kill", "--yes", &gone]).ok();
    phux(&server, &["rename", &kept, "hidden"]).ok();
    until("nothing is left of them", || {
        (!has(b"mark13") && !has(b"mark14")).then_some(())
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
        has(&path, bytes)
    })
}

fn has(file: &Path, bytes: &[u8]) -> bool {
    let there = std::fs::read(file).unwrap_or_default();
    there.windows(bytes.len()).any(|some| some == bytes)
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
