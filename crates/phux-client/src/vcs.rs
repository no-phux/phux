//! Client-side VCS branch inference for the sidebar's branch line.
//!
//! Derived from a pane's cwd (already on the wire) by walking up to the
//! enclosing `.git`, following worktree gitfiles, and reading `HEAD`: a
//! cached file read, never a `git` subprocess. [`BranchCache`] re-validates
//! only after a short TTL, and re-parses only when `HEAD`'s mtime changed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How long a cached per-cwd answer is served without re-checking the
/// filesystem: bounds the stat rate while keeping a `git switch` visible.
const REVALIDATE_TTL: Duration = Duration::from_secs(2);

/// One memoized answer for a cwd.
#[derive(Debug, Clone)]
struct CacheEntry {
    /// The `HEAD` file the answer was derived from; `None` when the cwd is
    /// not inside a git repository (a negative entry).
    head_path: Option<PathBuf>,
    /// `HEAD`'s mtime at derivation time (when the filesystem reports one).
    head_mtime: Option<SystemTime>,
    /// The derived branch label.
    branch: Option<String>,
    /// When this entry was last validated against the filesystem.
    checked_at: Instant,
}

/// Per-cwd branch memo. Owned by the attach driver; queried at chrome
/// refresh time.
#[derive(Debug, Default)]
pub struct BranchCache {
    entries: HashMap<PathBuf, CacheEntry>,
}

impl BranchCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The branch label for `cwd`, or `None` when it is not inside a git
    /// repository. Serves the memoized answer within the TTL; after that,
    /// re-reads `HEAD` only if its mtime changed (and re-walks from `cwd`
    /// when the repo disappeared or was never found).
    pub fn branch_for(&mut self, cwd: &Path) -> Option<String> {
        let now = Instant::now();
        if let Some(entry) = self.entries.get_mut(&cwd.to_path_buf()) {
            if now.duration_since(entry.checked_at) < REVALIDATE_TTL {
                return entry.branch.clone();
            }
            // TTL expired: cheap re-validation. A positive entry whose HEAD
            // mtime is unchanged keeps its answer without re-parsing.
            if let Some(head) = entry.head_path.clone() {
                let mtime = mtime_of(&head);
                if mtime.is_some() && mtime == entry.head_mtime {
                    entry.checked_at = now;
                    return entry.branch.clone();
                }
            }
        }
        // Miss, negative entry, or stale positive: full (still cheap) walk.
        let derived = phux_git::head(cwd);
        let entry = CacheEntry {
            head_mtime: derived
                .as_ref()
                .and_then(|(head, _)| mtime_of(head.as_path())),
            head_path: derived.as_ref().map(|(head, _)| head.clone()),
            branch: derived.map(|(_, branch)| branch),
            checked_at: now,
        };
        let branch = entry.branch.clone();
        self.entries.insert(cwd.to_path_buf(), entry);
        branch
    }
}

/// mtime of `path`, when the platform reports one.
fn mtime_of(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}
