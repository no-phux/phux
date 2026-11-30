//! Bounded checkout reads and index writes for a client on another machine.
//!
//! The server's checkout methods call these against the checkout a Terminal
//! is in. Every child runs under a deadline and an output cap, every path is
//! checkout-relative and checked before use, and reads never take the index
//! lock (`GIT_OPTIONAL_LOCKS=0`).

use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::Area;
use crate::bounded::{Bounded, Run, RunError, Stop};
use crate::status::{failure, parse_status};

mod entry;
mod parse;
mod pr;
mod show;
mod types;

use entry::read_entry;
use parse::{
    Counts, complete_records, file_diff, file_text, head_oid, is_binary, line_count,
    new_file_patch, parse_branch, parse_commit,
};
#[cfg(test)]
use parse::{text_at_line, tracking};
pub use pr::{Check, CheckState, PrState, PullRequest, ReviewDecision};
use types::Result;
pub use types::{
    BranchList, BranchRef, Change, CheckoutError, Commit, CommitDetail, CommitFile, EntryKind,
    FileDiff, FileText, Listing, ListingEntry, LogPage, Snapshot,
};

/// The longest a `git` read may run.
pub const GIT_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest an index write may run; clean filters and hooks can be slow.
pub const GIT_WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// The longest `gh` may run; it talks to the network.
pub const GH_TIMEOUT: Duration = Duration::from_secs(20);
/// Most text a diff or file read returns.
pub const MAX_TEXT_BYTES: usize = 1024 * 1024;
/// Most status entries, branches, or directory entries returned.
pub const MAX_ENTRIES: usize = 5000;
/// Most commits one log page returns.
pub const MAX_LOG_LIMIT: u32 = 100;
/// Most paths one stage or unstage names.
pub const MAX_PATHS: usize = 1024;

const MAX_LISTING_OUTPUT: usize = 8 * 1024 * 1024;
/// Untracked files counted for line totals, each at most [`MAX_TEXT_BYTES`].
const MAX_COUNTED_UNTRACKED: usize = 200;
/// Git's own binary sniff looks at the first 8000 bytes for a NUL.
const BINARY_SNIFF: usize = 8000;
/// A directory with more entries than this is cut without sorting the rest.
const MAX_SCANNED_ENTRIES: usize = 50_000;

/// One commit as [`parse_commit`] reads it.
const LOG_FORMAT: &str = "%H%x1f%h%x1f%an%x1f%ae%x1f%at%x1f%D%x1f%s";

const GIT_ENV: [(&str, &str); 4] = [
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_LITERAL_PATHSPECS", "1"),
    ("LC_ALL", "C"),
];
/// Plain text, no external tools, stable `a/` and `b/` prefixes.
const DIFF_FLAGS: [&str; 5] = [
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// A checkout-relative path: non-empty, plain components only, nothing that
/// names `.git`.
///
/// `a//b`, `a/./b`, and a trailing slash are refused rather than rewritten.
/// Log, diff, read, and stage collapse those three forms before this check;
/// this function does not.
pub fn relative(path: &str) -> Result<&str> {
    checked(path).map(|_| path)
}

fn checked(path: &str) -> Result<phux_protocol::share::path::RelPath> {
    phux_protocol::share::path::relative(path)
        .map_err(|error| CheckoutError::InvalidPath(format!("{path:?} {}", error.reason())))
}

/// The path Log, Diff, Read, and Stage hand to [`checked`].
///
/// `//`, an interior `/./`, and one trailing `/` are collapsed. `..`, a
/// leading `/` or `./`, NUL, and `.git` are not, so [`checked`] still
/// refuses them. [`phux_protocol::share::path::relative`] stays strict.
fn checkout_rel(path: &str) -> Result<phux_protocol::share::path::RelPath> {
    let collapsed = collapse_checkout_separators(path);
    checked(&collapsed)
}

fn collapse_checkout_separators(path: &str) -> String {
    if !path.contains("//") && !path.contains("/./") && !path.ends_with('/') {
        return path.to_owned();
    }
    let mut text = path.to_owned();
    loop {
        let collapsed = text.replace("//", "/").replace("/./", "/");
        if collapsed == text {
            break;
        }
        text = collapsed;
    }
    if text.len() > 1 && text.ends_with('/') {
        text.pop();
    }
    text
}

fn path_list(paths: &[String]) -> Result<Vec<String>> {
    if paths.is_empty() || paths.len() > MAX_PATHS {
        return Err(CheckoutError::InvalidRequest(format!(
            "name between 1 and {MAX_PATHS} paths"
        )));
    }
    paths
        .iter()
        .map(|path| checkout_rel(path).map(|rel| rel.as_str().to_owned()))
        .collect()
}

fn map_open(path: &str, error: &phux_beneath::Error) -> CheckoutError {
    match error.kind() {
        phux_beneath::ErrorKind::NotFound => {
            CheckoutError::NotFound(format!("{path} does not exist"))
        }
        phux_beneath::ErrorKind::Symlink => {
            CheckoutError::InvalidPath(format!("{path} crosses a symbolic link"))
        }
        phux_beneath::ErrorKind::Io => error.io_source().map_or_else(
            || CheckoutError::Io(format!("Could not open {path}")),
            |source| io_error(&format!("Could not open {path}"), source),
        ),
        _ => CheckoutError::InvalidPath(format!("{path:?} {}", error.reason())),
    }
}

fn io_error(what: &str, error: &io::Error) -> CheckoutError {
    if error.kind() == io::ErrorKind::NotFound {
        CheckoutError::NotFound(format!("{what}: {error}"))
    } else {
        CheckoutError::Io(format!("{what}: {error}"))
    }
}

/// One checkout, by its working tree's top level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    root: PathBuf,
}

impl Checkout {
    /// The checkout containing `dir`.
    pub fn open(dir: &Path) -> Result<Self> {
        if !dir.is_dir() {
            return Err(CheckoutError::NotFound(format!(
                "{} is not a directory",
                dir.display()
            )));
        }
        let out = git_in(dir, &["rev-parse", "--show-toplevel"], 4096)?;
        if !out.status.success() {
            return Err(CheckoutError::NotARepository);
        }
        let top = String::from_utf8(out.stdout).map_err(|_| CheckoutError::NotARepository)?;
        let root = PathBuf::from(top.trim_end_matches(['\n', '\r']));
        if root.as_os_str().is_empty() {
            return Err(CheckoutError::NotARepository);
        }
        Ok(Self { root })
    }

    /// The working tree's top level.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Branch, upstream, and every change with line counts.
    pub fn status(&self) -> Result<Snapshot> {
        let out = self.git_ok(
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--untracked-files=all",
            ],
            MAX_LISTING_OUTPUT,
        )?;
        let text = complete_records(&out);
        let status = parse_status(&text);
        let total = (!out.truncated).then_some(status.entries.len());
        let unstaged = self.numstat(false);
        let staged = self.numstat(true);
        let mut counted_untracked = 0;
        let mut truncated = out.truncated || status.entries.len() > MAX_ENTRIES;
        let mut changes = Vec::with_capacity(status.entries.len().min(MAX_ENTRIES));
        for entry in status.entries.into_iter().take(MAX_ENTRIES) {
            let counts = match entry.area {
                Area::Staged => staged.get(&entry.path).copied(),
                Area::Unstaged => unstaged.get(&entry.path).copied(),
                Area::Untracked if counted_untracked < MAX_COUNTED_UNTRACKED => {
                    counted_untracked += 1;
                    self.count_untracked(&entry.path)
                }
                Area::Untracked | Area::Conflicted => None,
            };
            let (added, deleted, binary) = counts.unwrap_or((None, None, false));
            changes.push(Change {
                area: entry.area,
                path: entry.path,
                from: entry.from,
                code: entry.code,
                added,
                deleted,
                binary,
            });
        }
        truncated |= unstaged.truncated || staged.truncated;
        Ok(Snapshot {
            branch: status.branch.name,
            head: head_oid(&text),
            upstream: status.branch.upstream,
            ahead: status.branch.ahead,
            behind: status.branch.behind,
            changes,
            truncated,
            total,
        })
    }

    /// One file's unified diff in `area`; an untracked file shows whole.
    pub fn diff(&self, path: &str, area: Area) -> Result<FileDiff> {
        let rel = checkout_rel(path)?;
        let path = rel.as_str();
        if area == Area::Untracked {
            // Read through the `openat` walk, never by name, so a component
            // swapped for a symlink cannot redirect what the patch shows.
            let (mode, bytes, cut) = read_entry(&self.root, path, MAX_TEXT_BYTES)?;
            let mut text = new_file_patch(path, mode, &bytes);
            let truncated = cut || text.len() > MAX_TEXT_BYTES;
            text.truncate(MAX_TEXT_BYTES);
            return Ok(file_diff(&text, truncated));
        }
        let mut args = vec!["diff"];
        if area == Area::Staged {
            args.push("--cached");
        }
        args.extend(DIFF_FLAGS);
        args.extend(["--", path]);
        let out = self.git(&args, MAX_TEXT_BYTES)?;
        if !out.status.success() {
            return Err(CheckoutError::Git(failure(&out.stderr, "")));
        }
        Ok(file_diff(&out.stdout, out.truncated))
    }

    /// `limit` commits after the newest `skip`, newest first; only those
    /// touching `path` when given.
    pub fn log(&self, skip: u32, limit: u32, path: Option<&str>) -> Result<LogPage> {
        let path = path.map(checkout_rel).transpose()?;
        if !self.has_head()? {
            return Ok(LogPage::default());
        }
        let limit = limit.clamp(1, MAX_LOG_LIMIT);
        let skip = format!("--skip={skip}");
        let count = format!("--max-count={}", limit + 1);
        let format = format!("--format={LOG_FORMAT}");
        let mut args = vec![
            "-c",
            "log.showSignature=false",
            "log",
            "--no-color",
            "-z",
            &format,
            &skip,
            &count,
            "HEAD",
            "--",
        ];
        args.extend(
            path.as_ref()
                .map(phux_protocol::share::path::RelPath::as_str),
        );
        let out = self.git_ok(&args, MAX_LISTING_OUTPUT)?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut commits: Vec<Commit> = text
            .split('\0')
            .filter_map(|record| parse_commit(record.trim_start_matches('\n')))
            .collect();
        let has_more = commits.len() > limit as usize;
        commits.truncate(limit as usize);
        Ok(LogPage { commits, has_more })
    }

    /// Local and remote-tracking branches with their upstream standing.
    pub fn branches(&self) -> Result<BranchList> {
        let head = self.git(&["symbolic-ref", "-q", "--short", "HEAD"], 4096)?;
        let current = head
            .status
            .success()
            .then(|| String::from_utf8_lossy(&head.stdout).trim().to_owned())
            .filter(|name| !name.is_empty());
        let out = self.git_ok(
            &[
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname)%1f%(refname:short)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(objectname:short)%1f%(committerdate:unix)%1f%(contents:subject)",
                "refs/heads",
                "refs/remotes",
            ],
            MAX_LISTING_OUTPUT,
        )?;
        let text = String::from_utf8_lossy(&out.stdout);
        let (mut local, remote): (Vec<_>, Vec<_>) = text
            .lines()
            .filter_map(|line| parse_branch(line, current.as_deref()))
            .partition(|branch| !branch.remote);
        local.extend(remote);
        let total = (!out.truncated).then_some(local.len());
        let truncated = out.truncated || local.len() > MAX_ENTRIES;
        local.truncate(MAX_ENTRIES);
        Ok(BranchList {
            current,
            branches: local,
            truncated,
            total,
        })
    }

    /// The entries of `dir` (empty for the top level), tracked and untracked
    /// alike, without `.git`.
    pub fn tree(&self, dir: &str) -> Result<Listing> {
        // Directory listings have always taken a trailing slash
        // (`tree("src/")`). The same collapse as log and read turns
        // `src/` and `a//b` into plain paths before the check.
        let rel = if dir.is_empty() {
            None
        } else {
            Some(checkout_rel(dir)?)
        };
        let prefix = rel
            .as_ref()
            .map(|rel| format!("{}/", rel.as_str()))
            .unwrap_or_default();
        let opened = rel
            .as_ref()
            .map_or_else(
                || phux_beneath::open_dir(&self.root, None),
                |rel| phux_beneath::open_dir(&self.root, Some(rel)),
            )
            .map_err(|error| map_open(dir, &error))?;
        let (found, scan_cut) = phux_beneath::list(opened, MAX_SCANNED_ENTRIES)
            .map_err(|error| io_error(&format!("Could not list {dir}"), &error))?;
        let mut entries: Vec<ListingEntry> = found
            .into_iter()
            .map(|found| {
                let kind = if found.symlink {
                    EntryKind::Symlink
                } else if found.directory {
                    EntryKind::Directory
                } else {
                    EntryKind::File
                };
                ListingEntry {
                    size: (kind == EntryKind::File).then_some(found.size),
                    name: found.name,
                    kind,
                    ignored: false,
                }
            })
            .collect();
        entries.sort_by(|a, b| {
            (a.kind != EntryKind::Directory, &a.name)
                .cmp(&(b.kind != EntryKind::Directory, &b.name))
        });
        let total = (!scan_cut).then_some(entries.len());
        let truncated = scan_cut || entries.len() > MAX_ENTRIES;
        entries.truncate(MAX_ENTRIES);
        self.mark_ignored(&prefix, &mut entries);
        Ok(Listing {
            entries,
            truncated,
            total,
        })
    }

    /// Up to `max_bytes` (at most [`MAX_TEXT_BYTES`]; zero means that cap) of
    /// a regular file as UTF-8 text.
    pub fn read(&self, path: &str, max_bytes: u32) -> Result<FileText> {
        let rel = checkout_rel(path)?;
        let cap = match usize::try_from(max_bytes) {
            Ok(0) | Err(_) => MAX_TEXT_BYTES,
            Ok(bytes) => bytes.min(MAX_TEXT_BYTES),
        };
        let opened =
            phux_beneath::open_file(&self.root, &rel).map_err(|error| map_open(path, &error))?;
        let meta = opened
            .metadata()
            .map_err(|error| io_error(&format!("Could not read {path}"), &error))?;
        if !meta.is_file() {
            return Err(CheckoutError::NotFound(format!("{path} is not a file")));
        }
        let mut bytes = Vec::with_capacity(cap.min(64 * 1024));
        opened
            .take(u64::try_from(cap).unwrap_or(u64::MAX))
            .read_to_end(&mut bytes)
            .map_err(|error| io_error(&format!("Could not read {path}"), &error))?;
        let truncated = meta.len() > bytes.len() as u64;
        Ok(file_text(meta.len(), bytes, truncated))
    }

    /// The current branch's pull request and its checks, from `gh`.
    pub fn pull_request(&self) -> Result<PullRequest> {
        pr::view(&self.root)
    }

    /// Add `paths` to the index.
    pub fn stage(&self, paths: &[String]) -> Result<()> {
        let paths = path_list(paths)?;
        let mut args = vec!["add", "--"];
        args.extend(paths.iter().map(String::as_str));
        self.git_write(&args)
    }

    /// Return `paths` in the index to `HEAD`; before the first commit, take
    /// them out of the index.
    pub fn unstage(&self, paths: &[String]) -> Result<()> {
        let paths = path_list(paths)?;
        let mut args = if self.has_head()? {
            vec!["reset", "-q", "--"]
        } else {
            vec!["rm", "--cached", "-q", "-r", "--ignore-unmatch", "--"]
        };
        args.extend(paths.iter().map(String::as_str));
        self.git_write(&args)
    }

    fn has_head(&self) -> Result<bool> {
        let out = self.git(&["rev-parse", "-q", "--verify", "HEAD^{commit}"], 4096)?;
        Ok(out.status.success())
    }

    /// `(added, deleted, binary)` per destination path.
    fn numstat(&self, cached: bool) -> Counts {
        let mut args = vec!["diff", "--numstat", "-z", "--no-ext-diff", "--no-textconv"];
        if cached {
            args.push("--cached");
        }
        match self.git(&args, MAX_LISTING_OUTPUT) {
            Ok(out) if out.status.success() => Counts::parse(&out.stdout, out.truncated),
            _ => Counts::default(),
        }
    }

    /// Line counts for a small untracked text file.
    fn count_untracked(&self, path: &str) -> Option<(Option<u32>, Option<u32>, bool)> {
        let parsed = checked(path).ok()?;
        let file = phux_beneath::open_file(&self.root, &parsed).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() > MAX_TEXT_BYTES as u64 {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX_TEXT_BYTES as u64)
            .read_to_end(&mut bytes)
            .ok()?;
        if is_binary(&bytes) {
            return Some((None, None, true));
        }
        Some((Some(line_count(&bytes)), Some(0), false))
    }

    fn mark_ignored(&self, prefix: &str, entries: &mut [ListingEntry]) {
        if entries.is_empty() {
            return;
        }
        let mut stdin = Vec::new();
        for entry in entries.iter() {
            stdin.extend_from_slice(prefix.as_bytes());
            stdin.extend_from_slice(entry.name.as_bytes());
            stdin.push(0);
        }
        // `check-ignore` refuses literal pathspecs. An ignore mark is a hint:
        // a failure leaves every entry unmarked rather than failing the
        // listing.
        let Ok(out) = run_git(
            &self.root,
            &["--no-literal-pathspecs", "check-ignore", "-z", "--stdin"],
            MAX_LISTING_OUTPUT,
            Some(stdin),
            Mode::Read,
        ) else {
            return;
        };
        // Exit 1: nothing is ignored.
        if !matches!(out.status.code(), Some(0 | 1)) {
            return;
        }
        let ignored: std::collections::HashSet<&[u8]> = out
            .stdout
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .collect();
        for entry in entries {
            let full = format!("{prefix}{}", entry.name);
            entry.ignored = ignored.contains(full.as_bytes());
        }
    }

    fn git(&self, args: &[&str], max_stdout: usize) -> Result<Bounded> {
        run_git(&self.root, args, max_stdout, None, Mode::Read)
    }

    /// Run an index write, stopped with `SIGTERM` first so Git can remove
    /// `index.lock` if it overruns.
    fn git_write(&self, args: &[&str]) -> Result<()> {
        let out = run_git(
            &self.root,
            args,
            64 * 1024,
            None,
            Mode::Write(GIT_WRITE_TIMEOUT),
        )?;
        if out.status.success() {
            Ok(())
        } else {
            Err(CheckoutError::Git(failure(
                &out.stderr,
                &String::from_utf8_lossy(&out.stdout),
            )))
        }
    }

    /// Run git and require success.
    fn git_ok(&self, args: &[&str], max_stdout: usize) -> Result<Bounded> {
        let out = self.git(args, max_stdout)?;
        if out.status.success() || out.truncated {
            Ok(out)
        } else {
            Err(CheckoutError::Git(failure(
                &out.stderr,
                &String::from_utf8_lossy(&out.stdout),
            )))
        }
    }
}

/// Whether a git run reads (killed at [`GIT_TIMEOUT`]) or writes the index
/// (stopped gracefully at its own deadline).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Read,
    Write(Duration),
}

fn git_in(dir: &Path, args: &[&str], max_stdout: usize) -> Result<Bounded> {
    run_git(dir, args, max_stdout, None, Mode::Read)
}

fn run_git(
    dir: &Path,
    args: &[&str],
    max_stdout: usize,
    stdin: Option<Vec<u8>>,
    mode: Mode,
) -> Result<Bounded> {
    // No fsmonitor: status and numstat would otherwise start or query a
    // daemon configured by the checkout itself.
    let mut full = vec![
        "-c",
        "core.quotePath=false",
        "-c",
        "color.ui=false",
        "-c",
        "core.fsmonitor=false",
    ];
    full.extend_from_slice(args);
    let (timeout, stop) = match mode {
        Mode::Read => (GIT_TIMEOUT, Stop::Kill),
        Mode::Write(timeout) => (timeout, Stop::Terminate),
    };
    let out = Run {
        program: "git",
        dir,
        args: &full,
        env: &GIT_ENV,
        timeout,
        max_stdout,
        stdin,
        stop,
    }
    .exec()
    .map_err(|error| match error {
        RunError::Timeout => CheckoutError::Timeout,
        RunError::Spawn(error) if error.kind() == std::io::ErrorKind::NotFound => {
            CheckoutError::GitUnavailable
        }
        RunError::Spawn(error) => CheckoutError::Git(format!("Could not run git: {error}")),
        RunError::Wait(message) => CheckoutError::Git(format!("git did not finish: {message}")),
    })?;
    // macOS's `/usr/bin/git` is a shim that fails this way without the
    // Command Line Tools.
    if !out.status.success()
        && (out
            .stderr
            .contains("xcrun: error: invalid active developer path")
            || out.stderr.contains("No developer tools were found"))
    {
        return Err(CheckoutError::GitUnavailable);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
