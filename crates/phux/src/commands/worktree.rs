//! `phux worktree` — git worktrees bound to sessions.
//!
//! A composition layer: it shells out to `git worktree` and reuses `new` / `ls`
//! / `kill`; the server learns nothing about git. A new session's name is a
//! pure function of the worktree path ([`session_name_for`]); which session
//! belongs to a worktree is read from the checkout it recorded ([`binding`]).
//! Every verb carries `--json`; `new` and `open` return the seed pane's
//! `terminal_id` so a fan-out script can send its first prompt.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::commands::WorktreeAction;

use super::git::{WorktreeInfo, git_bytes, git_text, parse_worktrees};
pub(crate) use binding::live_session_names;
use binding::{bindings, end_bound_session, live_sessions};
#[cfg(feature = "line2")]
pub(crate) use session::emit_binding;
use session::{NewRequest, run_new, run_open};

#[expect(
    unused_imports,
    reason = "preserve the crate-facing worktree API after extracting session lifecycle"
)]
pub(crate) use session::{TaskSession, create_task_worktree};

mod binding;
mod session;

/// Fallback session name when a worktree basename sanitizes to nothing;
/// `-s NAME` overrides.
const FALLBACK_NAME: &str = "worktree";

/// Derive the session name bound to a worktree path:
/// deterministic, with characters outside `[A-Za-z0-9._-]` collapsed to `-`
/// because the selector grammar reserves `:`, leading `@`/`#`, and a bare `.`.
#[must_use]
pub(crate) fn session_name_for(path: &Path) -> String {
    let base = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());

    let mut out = String::with_capacity(base.len());
    let mut last_was_dash = false;
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-' {
            // Collapse runs of `-` so `feat--foo` and `feat/@foo` do not
            // produce two different names for what reads as one label.
            if ch == '-' {
                if last_was_dash {
                    continue;
                }
                last_was_dash = true;
            } else {
                last_was_dash = false;
            }
            out.push(ch);
        } else if !last_was_dash {
            out.push('-');
            last_was_dash = true;
        }
    }

    // Strip selector sigils and separators from the edges. A name that starts
    // with `@` or `#` parses as a terminal id or a tag, not a session.
    let trimmed = out.trim_matches(|c| c == '-' || c == '.' || c == '@' || c == '#' || c == '=');
    if trimmed.is_empty() {
        return FALLBACK_NAME.to_owned();
    }
    trimmed.to_owned()
}

/// One worktree plus the session-binding view of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BoundWorktree {
    info: WorktreeInfo,
    session: String,
    /// Whether a session made in it exists right now. `None` when no
    /// server is running, which is a different fact from "not bound".
    bound: Option<bool>,
}

pub(crate) fn run(args: crate::commands::WorktreeArgs, socket: Option<PathBuf>) -> ExitCode {
    let action = args.action;
    match &action {
        WorktreeAction::List { path, json } => run_list(path, *json, socket.as_deref()),
        WorktreeAction::New {
            branch,
            path,
            from,
            session,
            repo,
            attach,
            json,
            command,
        } => run_new(NewRequest {
            branch,
            path: path.as_deref(),
            from: from.as_deref(),
            session: session.as_deref(),
            repo,
            socket,
            attach: *attach,
            json: *json,
            command: command.clone(),
        }),
        WorktreeAction::Open {
            target,
            repo,
            attach,
            json,
        } => run_open(target, repo, socket, *attach, *json),
        WorktreeAction::Remove {
            target,
            end_session,
            discard_changes,
            force,
            repo,
            json,
        } => {
            let consent = Consent {
                end_session: *end_session || *force,
                discard_changes: *discard_changes || *force,
                leave_doubtful: *force,
            };
            run_remove(target, consent, repo, socket.as_deref(), *json)
        }
    }
}

/// The `worktree new --json` / `open --json` document. `terminal_id` is the
/// point: the orchestrator needs the seed pane without a racy `ls` lookup.
fn binding_json(
    branch: Option<&str>,
    path: &Path,
    session: &str,
    terminal_id: u64,
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "branch": branch,
        "path": path,
        "session": session,
        "terminal_id": terminal_id,
    })
}

/// The `worktree remove --json` document. `killed_session` tells a teardown
/// script whether there was an agent to reap, `left_running` which session of
/// the worktree's name it did not touch.
fn removal_json(
    branch: Option<&str>,
    path: &Path,
    session: &str,
    killed_session: bool,
    left_running: Option<&str>,
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "branch": branch,
        "path": path,
        "session": session,
        "killed_session": killed_session,
        "left_running": Vec::from_iter(left_running),
        "removed": true,
    })
}

/// Report a failure: under `--json` one contract line on stderr with stdout
/// empty, otherwise the historical prose. Exit is `1` either way.
fn fail_json(json: bool, code: &'static str, message: &str, remedy: &str) -> ExitCode {
    crate::commands::json_err::Refusal::new(code, message.to_owned(), remedy, 1).emit(json)
}

fn run_list(path: &Path, json: bool, socket: Option<&Path>) -> ExitCode {
    let entries = match collect(path) {
        Ok(entries) => entries,
        // Every worktree verb now carries `--json`, and they
        // all report failure through the one shared contract.
        // The prose spelling is unchanged.
        Err(err) => {
            return fail_json(
                json,
                crate::commands::json_err::codes::WORKSPACE,
                &err,
                "run this inside a git repository, or pass a path to one",
            );
        }
    };
    // A missing server is not a listing failure — the worktrees are still
    // real. `bound` degrades to `None` and the human view says "-".
    let live = live_sessions(socket);
    let bound: Vec<BoundWorktree> = entries
        .into_iter()
        .map(|info| {
            let derived = session_name_for(&info.path);
            let found = live.as_ref().map(|sessions| {
                let binding = bindings(sessions, &info.path);
                binding.session(&derived).map(str::to_owned)
            });
            let bound = found.as_ref().map(Option::is_some);
            let session = found.flatten().unwrap_or(derived);
            BoundWorktree {
                info,
                session,
                bound,
            }
        })
        .collect();

    if json {
        print_list_json(&bound)
    } else {
        print_list_human(&bound);
        ExitCode::SUCCESS
    }
}

fn print_list_json(entries: &[BoundWorktree]) -> ExitCode {
    let rows: Vec<_> = entries
        .iter()
        .map(|entry| {
            serde_json::json!({
                "path": entry.info.path,
                "branch": entry.info.branch,
                "head": entry.info.head,
                "detached": entry.info.detached,
                "current": entry.info.current,
                "session": entry.session,
                "bound": entry.bound,
            })
        })
        .collect();
    crate::output::json(&serde_json::json!({ "schema_version": 1, "worktrees": rows }))
}

fn print_list_human(entries: &[BoundWorktree]) {
    for entry in entries {
        let marker = if entry.info.current { "*" } else { " " };
        let branch = entry.info.branch.as_deref().unwrap_or("(detached)");
        let bound = match entry.bound {
            Some(true) => "live",
            Some(false) => "-",
            None => "?",
        };
        outln!(
            "{marker} {:<24} {branch:<24} {} [{bound}]",
            entry.session,
            entry.info.path.display()
        );
    }
}

/// What the caller of `worktree remove` accepts beyond the plain case.
#[derive(Debug, Clone, Copy)]
struct Consent {
    /// Ending a session made there by something else, under another name.
    end_session: bool,
    /// Losing uncommitted and untracked files.
    discard_changes: bool,
    /// Leaving a session running that may be the worktree's own.
    leave_doubtful: bool,
}

fn run_remove(
    target: &str,
    consent: Consent,
    repo: &Path,
    socket: Option<&Path>,
    json: bool,
) -> ExitCode {
    let (root, entry) = match resolve_target(target, repo) {
        Ok(found) => found,
        Err(err) => return report(json, &err),
    };

    if let Some(refusal) = refuse_doomed_removal(&entry, consent.discard_changes) {
        return report(json, &refusal);
    }

    let ended = match end_bound_session(&entry.path, socket, consent, json) {
        Ok(ended) => ended,
        Err(refusal) => return report(json, &refusal),
    };
    let killed_session = ended.session.is_some();
    let name = (ended.session).unwrap_or_else(|| session_name_for(&entry.path));

    let path_str = entry.path.to_string_lossy().into_owned();
    let mut args: Vec<&str> = vec!["worktree", "remove"];
    if consent.discard_changes {
        args.push("--force");
    }
    args.push(&path_str);

    match git_bytes(&root, &args) {
        Ok(_) => {
            if json {
                return crate::output::json(&removal_json(
                    entry.branch.as_deref(),
                    &entry.path,
                    &name,
                    killed_session,
                    ended.left_running.as_deref(),
                ));
            }
            outln!("removed worktree {}", entry.path.display());
            ExitCode::SUCCESS
        }
        // The session is already gone by here, and the caller needs to know
        // that even though the removal failed — so the remedy says it and the
        // exit code still reports failure.
        Err(err) => fail_json(
            json,
            crate::commands::json_err::codes::WORKSPACE,
            &err,
            if killed_session {
                "git refused the removal after the bound session was already killed"
            } else {
                "git refused the removal; the message above is git's own"
            },
        ),
    }
}

/// Refusals git would issue anyway, checked BEFORE the session kill so a
/// refused remove has no side effects.
fn refuse_doomed_removal(entry: &WorktreeInfo, discard: bool) -> Option<Refusal> {
    if entry.current {
        return Some(Refusal::workspace(
            "refusing to remove the worktree you are standing in — run this from another checkout",
            "run this from another checkout",
        ));
    }
    if entry.is_main {
        return Some(Refusal::workspace(
            "refusing to remove the main working tree — git will not remove it either",
            "remove one of the repository's other worktrees instead",
        ));
    }
    if entry.locked {
        return Some(Refusal::workspace(
            format!(
                "{} is locked — run `git worktree unlock` first (the session was left running)",
                entry.path.display()
            ),
            "run `git worktree unlock` and retry",
        ));
    }
    if !discard && let Some(dirt) = dirty_summary(&entry.path) {
        return Some(Refusal::workspace(
            format!(
                "{} has {dirt} — commit, stash, or pass --discard-changes (the session was left running)",
                entry.path.display()
            ),
            "commit or stash the work, or pass --discard-changes to lose it",
        ));
    }
    None
}

/// Every worktree of the repo containing `path`.
fn collect(path: &Path) -> Result<Vec<WorktreeInfo>, String> {
    let root = repo_root(path)?;
    let output = git_bytes(&root, &["worktree", "list", "--porcelain", "-z"])?;
    parse_worktrees(&output, &root)
}

fn repo_root(path: &Path) -> Result<PathBuf, String> {
    let root = git_text(path, &["rev-parse", "--show-toplevel"])?;
    PathBuf::from(root.trim())
        .canonicalize()
        .map_err(|err| format!("could not canonicalize git worktree {}: {err}", root.trim()))
}

/// Resolve a `BRANCH | PATH | SESSION` argument to exactly one worktree,
/// trying path, then branch, then derived session name.
fn resolve_target(target: &str, repo: &Path) -> Result<(PathBuf, WorktreeInfo), Refusal> {
    // The two ways this fails are different failures and a machine caller
    // must be able to tell them apart: "you are not in a git repository" is
    // not "that worktree does not exist", and the remedies share nothing.
    const NOT_A_REPO: &str = "run this inside a git repository, or point --repo at one";
    let root = repo_root(repo).map_err(|err| Refusal::workspace(err, NOT_A_REPO))?;
    let entries = collect(&root).map_err(|err| Refusal::workspace(err, NOT_A_REPO))?;

    let canonical = Path::new(target).canonicalize().ok();
    let found = entries
        .iter()
        .find(|entry| {
            canonical
                .as_ref()
                .is_some_and(|want| entry.path.canonicalize().ok().as_ref() == Some(want))
        })
        .or_else(|| {
            entries
                .iter()
                .find(|entry| entry.branch.as_deref() == Some(target))
        })
        .or_else(|| {
            entries
                .iter()
                .find(|entry| session_name_for(&entry.path) == target)
        });

    found.map_or_else(
        || {
            Err(Refusal {
                code: crate::commands::json_err::codes::NO_SUCH_TARGET,
                message: format!(
                    "no worktree matches '{target}' — `phux worktree list` shows the paths, branches, and session names that do"
                ),
                remedy: "`phux worktree list` shows the paths, branches, and session names that resolve".to_owned(),
            })
        },
        |entry| Ok((root.clone(), entry.clone())),
    )
}

/// A failure with its `--json` code and its prose, kept together so the two
/// channels cannot disagree.
struct Refusal {
    code: &'static str,
    message: String,
    remedy: String,
}

impl Refusal {
    /// The repository or the checkout itself is the problem — not a git
    /// repository, git refused, a worktree that cannot be removed. Distinct
    /// from a miss: this is not "no such target".
    fn workspace(message: impl Into<String>, remedy: &str) -> Self {
        Self {
            code: crate::commands::json_err::codes::WORKSPACE,
            message: message.into(),
            remedy: remedy.to_owned(),
        }
    }
}

/// Report a [`Refusal`] on the channel `json` selects.
fn report(json: bool, err: &Refusal) -> ExitCode {
    fail_json(json, err.code, &err.message, &err.remedy)
}

/// Describe what makes `path` dirty (modified and untracked counted
/// separately), or `None` when clean. An unstattable worktree reads as clean:
/// this only ever adds a refusal, and git reports the real error.
fn dirty_summary(path: &Path) -> Option<String> {
    let output = git_bytes(path, &["status", "--porcelain"]).ok()?;
    let text = String::from_utf8(output).ok()?;
    summarize_porcelain(&text)
}

/// The pure half of [`dirty_summary`]: count `git status --porcelain` lines.
fn summarize_porcelain(text: &str) -> Option<String> {
    let mut modified = 0_usize;
    let mut untracked = 0_usize;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        if line.starts_with("??") {
            untracked = untracked.saturating_add(1);
        } else {
            modified = modified.saturating_add(1);
        }
    }

    match (modified, untracked) {
        (0, 0) => None,
        (0, u) => Some(format!("{u} untracked file(s)")),
        (m, 0) => Some(format!("{m} modified file(s)")),
        (m, u) => Some(format!("{m} modified and {u} untracked file(s)")),
    }
}

#[cfg(test)]
mod tests;
