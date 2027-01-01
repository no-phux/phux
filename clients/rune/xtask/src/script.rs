//! Stand-in programs that a test writes and then runs. xtask's tests include
//! this file too.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

/// Write `text` as the executable `path`.
///
/// `cargo test` runs every test on a thread of one process. A file this process
/// opened for writing is, for a moment, also open in each child that another
/// thread starts meanwhile, and Linux refuses to run a file open for writing
/// ("Text file busy"). So a shell writes it, and has ended before this returns.
pub(crate) fn script(path: &Path, text: &str) {
    let mut shell = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "script"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = shell.stdin.take().unwrap();
    stdin.write_all(text.as_bytes()).unwrap();
    drop(stdin);
    assert!(shell.wait().unwrap().success(), "write {}", path.display());
}

#[test]
fn a_script_runs_while_other_threads_start_programs() {
    let dir = tempfile::tempdir().unwrap();
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    Command::new("/usr/bin/true").status().unwrap();
                }
            });
        }
        let ran: Vec<_> = (0..200)
            .map(|turn| {
                let path = dir.path().join(format!("program-{turn}"));
                script(&path, "#!/bin/sh\nexit 0\n");
                Command::new(&path).status().map_err(|err| err.to_string())
            })
            .collect();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        for status in ran {
            assert!(status.unwrap().success());
        }
    });
}
