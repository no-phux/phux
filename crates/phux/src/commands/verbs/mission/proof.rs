//! The check behind a task that is done. phux runs it itself, so that "done"
//! is more than a word.

use std::io;
use std::path::Path;
use std::process::{Command, ExitStatus};
use std::time::Instant;

use super::record::Proof;
use crate::commands::git::git_text;

/// Run `command` here, with this terminal. Under `--json` what it prints goes
/// to stderr, since stdout is the answer's.
pub(super) fn check(command: &[String], json: bool) -> io::Result<(ExitStatus, Proof)> {
    let folder = std::env::current_dir()?;
    let before = tree(&folder);
    let started = Instant::now();
    let (program, args) = command
        .split_first()
        .ok_or_else(|| io::Error::other("there is no command"))?;
    let mut run = Command::new(program);
    run.args(args);
    if json {
        run.stdout(io::stderr());
    }
    let status = run.status()?;
    let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let clean = before.as_ref().is_some_and(|(_, clean)| *clean) && tree(&folder) == before;
    Ok((
        status,
        Proof {
            command: command.to_vec(),
            ms,
            folder: folder.display().to_string(),
            commit: before.map(|(commit, _)| commit),
            clean,
        },
    ))
}

/// The commit that is checked out, and whether the files are as in it.
fn tree(folder: &Path) -> Option<(String, bool)> {
    let commit = git_text(folder, &["rev-parse", "HEAD"]).ok()?;
    let changes = git_text(folder, &["status", "--porcelain"]).ok()?;
    Some((commit.trim().to_owned(), changes.is_empty()))
}
