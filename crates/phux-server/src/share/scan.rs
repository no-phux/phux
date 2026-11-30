//! A periodic look at the share directory for edits phux did not make.
//!
//! There is no filesystem watch. Every [`INTERVAL`] the server walks each
//! configured share from the directory descriptor it holds, and appends an
//! `external` row when a tracked file's bytes changed, appeared after the
//! first pass, or disappeared. The first complete pass records files phux
//! never wrote and does not journal them: there is no earlier byte to
//! compare. `.git` and `.phux-share` are not walked and not journaled.

use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_beneath::walk;
use phux_protocol::share::MAX_SHARE_FILE;
use phux_protocol::share::path::SharePath;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::journal::{self, Observed, Tracked};
use super::store::ShareStore;

/// How often the server looks.
pub(super) const INTERVAL: Duration = Duration::from_secs(30);

const DIR_CAP: usize = 10_000;
const FILE_CAP: usize = 100_000;
const FILE_FLAGS: libc::c_int =
    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
const DIR_FLAGS: libc::c_int =
    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;

struct Listed {
    path: String,
    size: u64,
    mtime: i64,
    ino: u64,
}

struct Walk {
    files: Vec<Listed>,
    complete: bool,
}

/// Start the scanner on this server's `LocalSet`. A disabled share does
/// nothing. Cancelling `token` stops the loop.
pub(super) fn spawn(state: crate::state::SharedState, token: CancellationToken) {
    tokio::task::spawn_local(async move {
        let mut tick = tokio::time::interval(INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                () = token.cancelled() => break,
                _ = tick.tick() => {
                    let jobs = jobs(&state);
                    if jobs.is_empty() {
                        continue;
                    }
                    let _ = tokio::task::spawn_blocking(move || {
                        for job in jobs {
                            if let Err(error) = scan_job(&job) {
                                tracing::warn!(share = %job.name, error, "share scan failed");
                            }
                        }
                    })
                    .await;
                }
            }
        }
    });
}

/// Compare `root` with the file table and journal the differences.
pub(super) fn run(root: BorrowedFd<'_>, conn: &mut Connection) -> Result<(), String> {
    let already = journal::baselined(conn)?;
    let walk = walk_tree(root)?;
    let mut known = journal::tracked(conn)?;
    for listed in &walk.files {
        reconcile(root, conn, &mut known, listed, already)?;
    }
    if walk.complete {
        finish(conn, known, already)?;
    }
    Ok(())
}

fn finish(
    conn: &mut Connection,
    known: std::collections::HashMap<String, Tracked>,
    already: bool,
) -> Result<(), String> {
    for (path, row) in known {
        if SharePath::parse(&path).is_err() {
            continue;
        }
        journal::external(
            conn,
            &Observed {
                path: &path,
                rev: row.rev,
                sha256: "",
                size: 0,
                mtime: 0,
                ino: 0,
                present: false,
            },
        )?;
    }
    if !already {
        journal::set_baselined(conn)?;
    }
    Ok(())
}

fn reconcile(
    root: BorrowedFd<'_>,
    conn: &mut Connection,
    known: &mut std::collections::HashMap<String, Tracked>,
    listed: &Listed,
    already: bool,
) -> Result<(), String> {
    let Some(row) = known.remove(&listed.path) else {
        return note_new(root, conn, listed, already);
    };
    if row.size == listed.size && row.mtime == listed.mtime && row.ino == listed.ino {
        return Ok(());
    }
    let sha = digest_of(root, &listed.path, listed.size);
    let changed = row.size != listed.size || sha.as_ref().is_some_and(|sha| sha != &row.sha256);
    if !changed {
        return journal::remember(
            conn,
            &listed.path,
            row.rev,
            sha.as_deref().unwrap_or(&row.sha256),
            listed.size,
            listed.mtime,
            listed.ino,
        );
    }
    journal::external(
        conn,
        &Observed {
            path: &listed.path,
            rev: row.rev.saturating_add(1),
            sha256: sha.as_deref().unwrap_or(""),
            size: listed.size,
            mtime: listed.mtime,
            ino: listed.ino,
            present: true,
        },
    )
    .map(|_| ())
}

fn note_new(
    root: BorrowedFd<'_>,
    conn: &mut Connection,
    listed: &Listed,
    already: bool,
) -> Result<(), String> {
    let sha = digest_of(root, &listed.path, listed.size).unwrap_or_default();
    if already {
        journal::external(
            conn,
            &Observed {
                path: &listed.path,
                rev: 1,
                sha256: &sha,
                size: listed.size,
                mtime: listed.mtime,
                ino: listed.ino,
                present: true,
            },
        )
        .map(|_| ())
    } else {
        journal::remember(
            conn,
            &listed.path,
            1,
            &sha,
            listed.size,
            listed.mtime,
            listed.ino,
        )
    }
}

fn walk_tree(root: BorrowedFd<'_>) -> Result<Walk, String> {
    let mut files = Vec::new();
    let mut complete = true;
    let mut budget = FILE_CAP;
    let root_dir = root
        .try_clone_to_owned()
        .map_err(|error| error.to_string())?;
    let mut stack = vec![(String::new(), root_dir)];
    while let Some((prefix, dir)) = stack.pop() {
        if !push_dir(
            root,
            dir,
            &prefix,
            &mut files,
            &mut stack,
            &mut budget,
            &mut complete,
        ) {
            break;
        }
    }
    Ok(Walk { files, complete })
}

fn push_dir(
    root: BorrowedFd<'_>,
    dir: OwnedFd,
    prefix: &str,
    files: &mut Vec<Listed>,
    stack: &mut Vec<(String, OwnedFd)>,
    budget: &mut usize,
    complete: &mut bool,
) -> bool {
    // `dup` shares the directory offset. A previous `readdir` leaves that
    // offset at the end, so rewind before listing or the next scan sees
    // an empty directory and reports every file removed.
    rewind(&dir);
    let Ok((found, truncated)) = phux_beneath::list(dir, DIR_CAP) else {
        *complete = false;
        return true;
    };
    if truncated {
        *complete = false;
    }
    for item in found {
        if *budget == 0 {
            *complete = false;
            return false;
        }
        let path = child(prefix, &item.name);
        if SharePath::parse(&path).is_err() || item.symlink {
            continue;
        }
        if item.directory {
            push_child(root, &path, stack, complete);
            continue;
        }
        if let Some(listed) = listed(root, &path) {
            *budget -= 1;
            files.push(listed);
        }
    }
    true
}

fn push_child(
    root: BorrowedFd<'_>,
    path: &str,
    stack: &mut Vec<(String, OwnedFd)>,
    complete: &mut bool,
) {
    let Ok(parsed) = SharePath::parse(path) else {
        return;
    };
    match walk(root, parsed.as_rel(), DIR_FLAGS) {
        Ok(child) => stack.push((path.to_owned(), child)),
        Err(_) => *complete = false,
    }
}

fn rewind(dir: &OwnedFd) {
    // SAFETY: `dir` is an open directory. Seeking to the start does not
    // follow a path.
    let _ = unsafe { libc::lseek(dir.as_raw_fd(), 0, libc::SEEK_SET) };
}

fn child(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

fn listed(root: BorrowedFd<'_>, path: &str) -> Option<Listed> {
    let parsed = SharePath::parse(path).ok()?;
    let fd = walk(root, parsed.as_rel(), FILE_FLAGS).ok()?;
    let file = std::fs::File::from(fd);
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    Some(Listed {
        path: path.to_owned(),
        size: meta.len(),
        mtime: meta.mtime(),
        ino: meta.ino(),
    })
}

fn digest_of(root: BorrowedFd<'_>, path: &str, size: u64) -> Option<String> {
    if size > MAX_SHARE_FILE {
        return None;
    }
    let parsed = SharePath::parse(path).ok()?;
    let fd = walk(root, parsed.as_rel(), FILE_FLAGS).ok()?;
    let mut file = std::fs::File::from(fd);
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 8192];
    loop {
        let read = std::io::Read::read(&mut file, &mut buf).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Some(hex::encode(hasher.finalize()))
}

struct Job {
    name: String,
    root: PathBuf,
    database: PathBuf,
}

fn jobs(state: &crate::state::SharedState) -> Vec<Job> {
    let (enabled, entries) = state.with(|server| {
        let share = &server.config().server_env.share;
        (share.enabled, share.entries.clone())
    });
    if !enabled {
        return Vec::new();
    }
    let state_dir = crate::telemetry::state_dir();
    entries
        .iter()
        .filter_map(|entry| job(entry, &state_dir))
        .collect()
}

fn job(entry: &phux_config::ShareEntry, state_dir: &Path) -> Option<Job> {
    let root = phux_config::resolve_share_root(&entry.path).ok()?;
    if !root.is_dir() {
        return None;
    }
    Some(Job {
        name: entry.name.clone(),
        root,
        database: state_dir.join("share").join(format!("{}.db", entry.name)),
    })
}

fn scan_job(job: &Job) -> Result<(), String> {
    let mut store = ShareStore::open(&job.root, &job.database)?;
    store.scan()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use phux_protocol::share::{ShareAnswer, ShareChangeOp, ShareRequest};

    fn temp(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phux-share-scan-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_scan_interval_is_thirty_seconds() {
        assert_eq!(INTERVAL, Duration::from_secs(30));
    }

    #[test]
    fn an_external_edit_is_journaled_and_reserved_names_are_not() {
        let dir = temp("external");
        let root = dir.join("notes");
        std::fs::create_dir_all(&root).unwrap();
        let database = dir.join("notes.db");
        let mut store = ShareStore::open(&root, &database).unwrap();
        let wrote = store.perform(ShareRequest::Write {
            path: "note".to_owned(),
            if_absent: false,
            idempotency_key: None,
            offset: 0,
            data: b"old".to_vec(),
            end: true,
        });
        assert!(matches!(wrote, ShareAnswer::Write { staged: false, .. }));
        std::fs::write(root.join("note"), b"newer").unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git").join("config"), b"secret").unwrap();
        std::fs::create_dir_all(root.join(".phux-share")).unwrap();
        std::fs::write(root.join(".phux-share").join("secret"), b"secret").unwrap();
        std::fs::write(root.join(".PHUX-SHARE"), b"secret").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", root.join("link")).unwrap();
        store.scan().unwrap();
        let ShareAnswer::Changes { changes } = store.poll_changes(0, 100).unwrap() else {
            panic!("cursor");
        };
        let external: Vec<_> = changes
            .iter()
            .filter(|change| change.op == ShareChangeOp::External)
            .map(|change| change.path.as_str())
            .collect();
        assert_eq!(external, vec!["note"]);
        assert!(changes.iter().all(|change| {
            SharePath::parse(&change.path).is_ok()
                && !change.path.contains("passwd")
                && !change.path.to_ascii_lowercase().contains(".phux-share")
                && !change.path.to_ascii_lowercase().contains(".git")
        }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_created_outside_after_the_first_pass_is_external() {
        let dir = temp("appear");
        let root = dir.join("notes");
        std::fs::create_dir_all(&root).unwrap();
        let mut store = ShareStore::open(&root, &dir.join("notes.db")).unwrap();
        std::fs::write(root.join("already"), b"there").unwrap();
        store.scan().unwrap();
        let ShareAnswer::Changes { changes } = store.poll_changes(0, 100).unwrap() else {
            panic!("cursor");
        };
        assert!(
            changes.is_empty(),
            "the first pass only records what was already there"
        );
        std::fs::write(root.join("later"), b"appeared").unwrap();
        store.scan().unwrap();
        let ShareAnswer::Changes { changes } = store.poll_changes(0, 100).unwrap() else {
            panic!("cursor");
        };
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!(changes[0].op, ShareChangeOp::External);
        assert_eq!(changes[0].path, "later");
        assert!(changes[0].actor_credential.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
