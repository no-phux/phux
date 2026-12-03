//! A periodic look at the share directory for edits phux did not make.
//!
//! There is no filesystem watch. Every [`INTERVAL`] the server walks each
//! configured share from the directory descriptor it holds, and appends an
//! `external` row when a tracked file's bytes changed, appeared after the
//! first pass, or disappeared. The first complete pass records files phux
//! never wrote and does not journal them: there is no earlier byte to
//! compare. `.git` and `.phux-share` are not walked and not journaled.

use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_beneath::walk;
use phux_protocol::share::MAX_SHARE_FILE;
use phux_protocol::share::path::SharePath;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use phux_protocol::share::ShareChangeOp;

use super::journal::{self, Tracked};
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
    mtime_ns: i64,
    ctime_ns: i64,
    ino: u64,
}

/// Runs after the file-table snapshot and before the walk. Tests publish
/// in that window.
#[cfg(test)]
pub(super) static AFTER_SNAPSHOT: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>> =
    std::sync::Mutex::new(None);
/// Runs after the walk and before the reconcile transaction.
#[cfg(test)]
pub(super) static AFTER_WALK: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>> =
    std::sync::Mutex::new(None);
/// Runs once, after the walk, before a removal is re-stat'd.
#[cfg(test)]
pub(super) static BEFORE_REMOVE: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>> =
    std::sync::Mutex::new(None);
/// Runs on the first hash, outside any transaction.
#[cfg(test)]
pub(super) static DURING_HASH: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>> =
    std::sync::Mutex::new(None);
/// Opens of a child path from the share root. `listed` must not add one.
#[cfg(test)]
pub(super) static DESCENTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn descend(
    root: BorrowedFd<'_>,
    rel: &phux_protocol::share::path::RelPath,
    flags: libc::c_int,
) -> Result<OwnedFd, phux_beneath::Error> {
    #[cfg(test)]
    DESCENTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    walk(root, rel, flags)
}

#[cfg(test)]
pub(super) static FORCE_INCOMPLETE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

struct Walk {
    files: Vec<Listed>,
    complete: bool,
}

/// Whether the scanner should arm its timer. Zero shares means no timer.
pub(super) fn should_tick(state: &crate::state::SharedState) -> bool {
    !jobs(state).is_empty()
}

/// Start the scanner on this server's `LocalSet`. A disabled share, or a
/// server with no folders, does not start the timer.
pub(super) fn spawn(state: crate::state::SharedState, token: CancellationToken) {
    if !should_tick(&state) {
        return;
    }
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
///
/// The file table is read before the walk. Hashing and stating happen
/// outside a transaction. Short immediate transactions then re-check and
/// append, about [`BATCH`] rows at a time, with one retention and one wake.
pub(super) fn run(
    root: BorrowedFd<'_>,
    conn: &mut Connection,
    key: &str,
    excludes: &[String],
) -> Result<(), String> {
    let already = journal::baselined(conn)?;
    let known = journal::tracked(conn)?;
    #[cfg(test)]
    run_hook(&AFTER_SNAPSHOT);
    let walk = walk_tree(root, excludes)?;
    #[cfg(test)]
    let walk = held_incomplete(walk);
    #[cfg(test)]
    run_hook(&AFTER_WALK);
    apply(root, conn, key, known, &walk, already, excludes)
}

#[cfg(test)]
fn run_hook(hook: &std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>) {
    let taken = hook
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(hook) = taken {
        hook();
    }
}

#[cfg(test)]
fn held_incomplete(mut walk: Walk) -> Walk {
    if FORCE_INCOMPLETE.load(std::sync::atomic::Ordering::Relaxed) {
        walk.complete = false;
    }
    walk
}

const BATCH: usize = 500;

struct Plan {
    path: String,
    kind: PlanKind,
    rev: u64,
    sha: String,
    size: u64,
    mtime: i64,
    mtime_ns: i64,
    ctime_ns: i64,
    ino: u64,
    changed: bool,
}

enum PlanKind {
    Present,
    New,
    Gone,
}

fn apply(
    root: BorrowedFd<'_>,
    conn: &mut Connection,
    key: &str,
    mut known: std::collections::HashMap<String, Tracked>,
    walk: &Walk,
    already: bool,
    excludes: &[String],
) -> Result<(), String> {
    let mut plans = Vec::new();
    for listed in &walk.files {
        if path_excluded(&listed.path, excludes) {
            continue;
        }
        if let Some(row) = known.remove(&listed.path) {
            if row.size == listed.size
                && row.mtime_ns == listed.mtime_ns
                && row.ctime_ns == listed.ctime_ns
            {
                continue;
            }
            let sha = digest_of(root, &listed.path, listed.size);
            let changed =
                row.size != listed.size || sha.as_ref().is_some_and(|sha| sha != &row.sha256);
            plans.push(plan_of(
                &listed.path,
                PlanKind::Present,
                row.rev,
                sha.unwrap_or_else(|| if changed { String::new() } else { row.sha256 }),
                listed,
                changed,
            ));
        } else {
            let sha = digest_of(root, &listed.path, listed.size).unwrap_or_default();
            plans.push(plan_of(
                &listed.path,
                PlanKind::New,
                1,
                sha,
                listed,
                already,
            ));
        }
    }
    if walk.complete {
        #[cfg(test)]
        run_hook(&BEFORE_REMOVE);
        for (path, row) in known {
            if path_excluded(&path, excludes)
                || SharePath::parse(&path).is_err()
                || still_there(root, &path)
            {
                continue;
            }
            plans.push(Plan {
                path,
                kind: PlanKind::Gone,
                rev: row.rev,
                sha: String::new(),
                size: 0,
                mtime: 0,
                mtime_ns: 0,
                ctime_ns: 0,
                ino: 0,
                changed: true,
            });
        }
    }
    let mut wake = false;
    for chunk in plans.chunks(BATCH) {
        commit_chunk(conn, chunk, already, &mut wake)?;
    }
    let tx = immediate(conn)?;
    if walk.complete {
        journal::set_baselined(&tx)?;
        journal::set_incomplete(&tx, false)?;
    } else {
        journal::set_incomplete(&tx, true)?;
    }
    finish(tx, key, wake)
}

fn plan_of(
    path: &str,
    kind: PlanKind,
    rev: u64,
    sha: String,
    listed: &Listed,
    changed: bool,
) -> Plan {
    Plan {
        path: path.to_owned(),
        kind,
        rev,
        sha,
        size: listed.size,
        mtime: listed.mtime,
        mtime_ns: listed.mtime_ns,
        ctime_ns: listed.ctime_ns,
        ino: listed.ino,
        changed,
    }
}

fn commit_chunk(
    conn: &mut Connection,
    chunk: &[Plan],
    already: bool,
    wake: &mut bool,
) -> Result<(), String> {
    let tx = immediate(conn)?;
    for plan in chunk {
        match plan.kind {
            PlanKind::Present => commit_present(&tx, plan, wake)?,
            PlanKind::New => commit_new(&tx, plan, already, wake)?,
            PlanKind::Gone => commit_gone(&tx, plan, wake)?,
        }
    }
    tx.commit().map_err(|error| error.to_string())
}

fn commit_present(conn: &Connection, plan: &Plan, wake: &mut bool) -> Result<(), String> {
    let current = journal::tracked_one(conn, &plan.path)?;
    if current.as_ref().is_some_and(|live| live.rev != plan.rev) {
        return Ok(());
    }
    let rev = if plan.changed {
        plan.rev.saturating_add(1)
    } else {
        plan.rev
    };
    if plan.changed {
        let _ = journal::append_change(
            conn,
            &plan.path,
            ShareChangeOp::External,
            rev,
            &plan.sha,
            plan.size,
            "",
        )?;
        *wake = true;
    }
    remember_plan(conn, plan, rev)
}

fn commit_new(
    conn: &Connection,
    plan: &Plan,
    already: bool,
    wake: &mut bool,
) -> Result<(), String> {
    if journal::tracked_one(conn, &plan.path)?.is_some() {
        return Ok(());
    }
    if already {
        let _ = journal::append_change(
            conn,
            &plan.path,
            ShareChangeOp::External,
            1,
            &plan.sha,
            plan.size,
            "",
        )?;
        *wake = true;
    }
    remember_plan(conn, plan, 1)
}

fn commit_gone(conn: &Connection, plan: &Plan, wake: &mut bool) -> Result<(), String> {
    let Some(live) = journal::tracked_one(conn, &plan.path)? else {
        return Ok(());
    };
    if live.rev != plan.rev {
        return Ok(());
    }
    db_delete(conn, &plan.path)?;
    let _ = journal::append_change(
        conn,
        &plan.path,
        ShareChangeOp::External,
        plan.rev,
        "",
        0,
        "",
    )?;
    *wake = true;
    Ok(())
}

fn remember_plan(conn: &Connection, plan: &Plan, rev: u64) -> Result<(), String> {
    journal::remember(
        conn,
        &super::db::FileStamp {
            path: &plan.path,
            rev,
            sha256: &plan.sha,
            size: plan.size,
            mtime: plan.mtime,
            mtime_ns: plan.mtime_ns,
            ctime_ns: plan.ctime_ns,
            ino: plan.ino,
        },
    )
}

fn immediate(conn: &mut Connection) -> Result<rusqlite::Transaction<'_>, String> {
    conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())
}

fn finish(tx: rusqlite::Transaction<'_>, key: &str, wake: bool) -> Result<(), String> {
    journal::retain_now(&tx)?;
    let head = crate::share::db::seq(&tx).unwrap_or(0);
    tx.commit().map_err(|error| error.to_string())?;
    if wake {
        journal::poke(key, head);
    } else {
        journal::note_head(key, head);
    }
    Ok(())
}

fn still_there(root: BorrowedFd<'_>, path: &str) -> bool {
    let Ok(parsed) = SharePath::parse(path) else {
        return false;
    };
    stamp(root, parsed.as_rel()) != (0, 0)
}

fn db_delete(conn: &rusqlite::Connection, path: &str) -> Result<(), String> {
    conn.execute("DELETE FROM files WHERE path = ?1", [path])
        .map(|_rows| ())
        .map_err(|error| error.to_string())
}

fn path_excluded(path: &str, excludes: &[String]) -> bool {
    SharePath::parse(path)
        .is_ok_and(|parsed| phux_protocol::share::path::path_is_excluded(&parsed, excludes))
}

fn walk_tree(root: BorrowedFd<'_>, excludes: &[String]) -> Result<Walk, String> {
    let mut files = Vec::new();
    let mut complete = true;
    let mut budget = FILE_CAP;
    let root_dir = root
        .try_clone_to_owned()
        .map_err(|error| error.to_string())?;
    let mut stack = vec![(String::new(), root_dir)];
    {
        let mut accum = Accum {
            files: &mut files,
            stack: &mut stack,
            budget: &mut budget,
            complete: &mut complete,
        };
        loop {
            let Some((prefix, dir)) = accum.stack.pop() else {
                break;
            };
            if !push_dir(root, dir, &prefix, excludes, &mut accum) {
                break;
            }
        }
    }
    Ok(Walk { files, complete })
}

struct Accum<'a> {
    files: &'a mut Vec<Listed>,
    stack: &'a mut Vec<(String, OwnedFd)>,
    budget: &'a mut usize,
    complete: &'a mut bool,
}

fn push_dir(
    root: BorrowedFd<'_>,
    dir: OwnedFd,
    prefix: &str,
    excludes: &[String],
    accum: &mut Accum<'_>,
) -> bool {
    // `dup` shares the directory offset. A previous `readdir` leaves that
    // offset at the end, so rewind before listing or the next scan sees
    // an empty directory and reports every file removed.
    rewind(&dir);
    let Ok(stat_dir) = dir.try_clone() else {
        *accum.complete = false;
        return true;
    };
    let Ok((found, truncated)) = phux_beneath::list(dir, DIR_CAP) else {
        *accum.complete = false;
        return true;
    };
    if truncated {
        *accum.complete = false;
    }
    for item in found {
        if *accum.budget == 0 {
            *accum.complete = false;
            return false;
        }
        let path = child(prefix, &item.name);
        if SharePath::parse(&path).is_err() || item.symlink || path_excluded(&path, excludes) {
            continue;
        }
        if item.directory {
            push_child(root, &path, accum.stack, accum.complete);
            continue;
        }
        if let Some(times) = fstat_file(&stat_dir, &item.name) {
            *accum.budget -= 1;
            accum.files.push(Listed {
                path,
                size: times.size,
                mtime: times.mtime,
                mtime_ns: times.mtime_ns,
                ctime_ns: times.ctime_ns,
                ino: times.ino,
            });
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
    match descend(root, parsed.as_rel(), DIR_FLAGS) {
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

struct Times {
    size: u64,
    mtime: i64,
    mtime_ns: i64,
    ctime_ns: i64,
    ino: u64,
}

fn parent_dir(
    root: BorrowedFd<'_>,
    rel: &phux_protocol::share::path::RelPath,
) -> Option<(OwnedFd, String)> {
    let name = rel.file_name().to_owned();
    let dir = match rel.parent() {
        Some(parent) => descend(root, &parent, DIR_FLAGS).ok()?,
        None => root.try_clone_to_owned().ok()?,
    };
    Some((dir, name))
}

/// Nanosecond mtime and ctime of `rel`, via `fstatat` on its parent.
pub(super) fn stamp(root: BorrowedFd<'_>, rel: &phux_protocol::share::path::RelPath) -> (i64, i64) {
    parent_dir(root, rel)
        .and_then(|(dir, name)| fstat_file(&dir, &name))
        .map_or((0, 0), |times| (times.mtime_ns, times.ctime_ns))
}

fn fstat_file(dir: &OwnedFd, name: &str) -> Option<Times> {
    let c_name = std::ffi::CString::new(name).ok()?;
    // SAFETY: libc::stat contains integer fields and padding; all-zero is valid.
    let mut stat = unsafe { std::mem::zeroed::<libc::stat>() };
    // SAFETY: dir is open, c_name is NUL-terminated and stat is writable.
    // fstatat does not retain either pointer; rc is checked before using the result.
    let rc = unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            c_name.as_ptr(),
            std::ptr::from_mut(&mut stat),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if rc != 0 || stat.st_mode & libc::S_IFMT != libc::S_IFREG {
        return None;
    }
    Some(Times {
        size: u64::try_from(stat.st_size).unwrap_or(0),
        mtime: stat.st_mtime,
        mtime_ns: nsec(mtime_seconds(&stat), mtime_nsec(&stat)),
        ctime_ns: nsec(ctime_seconds(&stat), ctime_nsec(&stat)),
        ino: stat.st_ino,
    })
}

const fn nsec(seconds: i64, nanos: i64) -> i64 {
    seconds.saturating_mul(1_000_000_000).saturating_add(nanos)
}

const fn mtime_seconds(stat: &libc::stat) -> i64 {
    stat.st_mtime
}
const fn mtime_nsec(stat: &libc::stat) -> i64 {
    stat.st_mtime_nsec
}
const fn ctime_seconds(stat: &libc::stat) -> i64 {
    stat.st_ctime
}
const fn ctime_nsec(stat: &libc::stat) -> i64 {
    stat.st_ctime_nsec
}

fn digest_of(root: BorrowedFd<'_>, path: &str, size: u64) -> Option<String> {
    #[cfg(test)]
    run_hook(&DURING_HASH);
    if size > MAX_SHARE_FILE {
        return None;
    }
    let parsed = SharePath::parse(path).ok()?;
    let fd = descend(root, parsed.as_rel(), FILE_FLAGS).ok()?;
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
    excludes: Vec<String>,
}

fn jobs(state: &crate::state::SharedState) -> Vec<Job> {
    let door = state.with(|server| server.federation().adopter().share().clone());
    let cfg = match door.share_cfg() {
        Ok(cfg) => cfg,
        Err(error) => {
            tracing::warn!("{error}");
            return Vec::new();
        }
    };
    if !cfg.enabled {
        return Vec::new();
    }
    let entries = cfg.entries;
    let excludes = cfg.excludes;
    if let Some(message) = phux_protocol::share::path::share_exclude_fault(&excludes) {
        tracing::warn!("{message}");
        return Vec::new();
    }
    if let Some(message) = phux_protocol::share::path::share_exclude_fault(&excludes) {
        tracing::warn!("{message}");
        return Vec::new();
    }
    let state_dir = crate::telemetry::state_dir();
    entries
        .iter()
        .filter_map(|entry| job(entry, &state_dir, &excludes))
        .collect()
}

fn job(entry: &phux_config::ShareEntry, state_dir: &Path, excludes: &[String]) -> Option<Job> {
    let root = phux_config::resolve_share_root(&entry.path).ok()?;
    if !root.is_dir() {
        return None;
    }
    Some(Job {
        name: entry.name.clone(),
        root,
        database: state_dir.join("share").join(format!("{}.db", entry.name)),
        excludes: excludes.to_vec(),
    })
}

fn scan_job(job: &Job) -> Result<(), String> {
    let mut store = ShareStore::open(&job.root, &job.database)?;
    store.excludes.clone_from(&job.excludes);
    store.scan()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "scan_tests.rs"]
mod tests;
