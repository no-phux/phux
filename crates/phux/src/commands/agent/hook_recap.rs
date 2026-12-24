//! `phux agent hook-recap TARGET`: when a Claude turn stops, write the
//! pane's `phux.recap/v1` record from the hook payload on stdin: the turn's
//! last assistant message (as `hook-transcript` reads it) and `git diff
//! --numstat HEAD` of the payload's `cwd`, untracked files included. Runs
//! on the host, where the working directory is; clients only show it.
//!
//! Never fails: a hook must not break Claude, so every problem exits 0.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use phux_client::agent_transcript::one_line;
use phux_client_core::recap::{DiffStat, MAX_RECAP_BYTES, RECAP_MESSAGE_CHARS, Recap};
use serde_json::Value;

use super::record::with_target_pane;

/// Largest payload read; a `Stop` payload is small.
const MAX_PAYLOAD_BYTES: u64 = 1024 * 1024;
/// Untracked files whose lines are counted; past this they count as files.
const COUNTED_UNTRACKED: usize = 200;
/// Largest untracked file whose lines are counted.
const MAX_COUNTED_BYTES: u64 = 1024 * 1024;

pub(super) fn run(target: &str, socket: Option<PathBuf>) -> ExitCode {
    let mut raw = Vec::new();
    let read = std::io::stdin()
        .lock()
        .take(MAX_PAYLOAD_BYTES)
        .read_to_end(&mut raw);
    let Some(recap) = read.ok().and_then(|_| recap(&raw, diff_stat)) else {
        return ExitCode::SUCCESS;
    };
    let value = serde_json::to_vec(&recap).unwrap_or_default();
    if value.len() > MAX_RECAP_BYTES {
        return ExitCode::SUCCESS;
    }
    // Best effort: a refused or failed write says nothing to the hook.
    let _ = with_target_pane(
        Some(target),
        socket,
        "agent hook-recap",
        None,
        false,
        move |conn, pane| {
            Box::pin(async move {
                let _ = phux_client::note::post_recap(conn, 100, &pane, value).await?;
                Ok(ExitCode::SUCCESS)
            })
        },
    );
    ExitCode::SUCCESS
}

/// The recap a `Stop` payload makes; `diff` reads a working directory
/// (injected for tests). `None` for any other event.
fn recap(raw: &[u8], diff: impl Fn(&Path) -> Option<DiffStat>) -> Option<Recap> {
    let payload: Value = serde_json::from_slice(raw).ok()?;
    if payload.get("hook_event_name")?.as_str()? != "Stop" {
        return None;
    }
    let message = super::hook_transcript::last_message(&payload).unwrap_or_default();
    let diff = (payload.get("cwd").and_then(Value::as_str)).and_then(|cwd| diff(Path::new(cwd)));
    let recap = Recap {
        message: one_line(&message, RECAP_MESSAGE_CHARS),
        diff,
    };
    (!recap.message.is_empty() || recap.diff.is_some()).then_some(recap)
}

/// How `cwd`'s repository differs from `HEAD`: tracked changes from `git
/// diff --numstat`, and each untracked, unignored file as added lines.
/// `None` outside a repository or before its first commit.
fn diff_stat(cwd: &Path) -> Option<DiffStat> {
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let mut stat = DiffStat::from_numstat(&git(&["diff", "--numstat", "HEAD"])?);
    let untracked = git(&[
        "ls-files",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
        ":/",
    ])?;
    for (index, path) in untracked.split('\0').filter(|p| !p.is_empty()).enumerate() {
        stat.files += 1;
        if index < COUNTED_UNTRACKED {
            stat.added += lines(&cwd.join(path));
        }
    }
    Some(stat)
}

/// A text file's lines; a binary or large one counts none, as numstat would.
fn lines(path: &Path) -> u64 {
    let Ok(bytes) = std::fs::read(path) else {
        return 0;
    };
    if bytes.len() as u64 > MAX_COUNTED_BYTES || bytes.contains(&0) {
        return 0;
    }
    String::from_utf8_lossy(&bytes).lines().count() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    fn stop(extra: &str) -> Vec<u8> {
        format!(r#"{{"hook_event_name":"Stop","cwd":"/repo"{extra}}}"#).into_bytes()
    }

    fn recap_of(raw: &[u8]) -> Option<Recap> {
        recap(raw, |_| None)
    }

    #[test]
    fn a_stop_recaps_the_last_message_and_the_repo() {
        let one = DiffStat {
            files: 1,
            added: 1,
            deleted: 1,
        };
        let raw = stop(r#","last_assistant_message":"Fixed the\n rounding.""#);
        let recapped = recap(&raw, |cwd| (cwd == Path::new("/repo")).then_some(one));
        let expected = Recap {
            message: "Fixed the rounding.".into(),
            diff: Some(one),
        };
        assert_eq!(recapped, Some(expected.clone()));
        // Outside a repository: the message, no row.
        let bare = Recap {
            diff: None,
            ..expected
        };
        assert_eq!(recap_of(&raw), Some(bare));
        // Not a stop, or nothing to say: no record.
        assert!(recap_of(br#"{"hook_event_name":"UserPromptSubmit","prompt":"hi"}"#).is_none());
        assert!(recap_of(&stop("")).is_none());
    }

    #[test]
    fn a_real_repo_counts_tracked_and_untracked_changes() -> Outcome {
        let dir = tempfile::TempDir::new()?;
        let root = dir.path();
        let git = |args: &[&str]| -> Outcome {
            let status = Command::new("git")
                .arg("-C")
                .arg(root)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()?
                .status;
            assert!(status.success(), "git {args:?}");
            Ok(())
        };
        assert_eq!(diff_stat(root), None, "not a repository");
        git(&["init", "-q"])?;
        std::fs::write(root.join("money.ts"), "a\nb\n")?;
        git(&["add", "money.ts"])?;
        git(&["commit", "-q", "-m", "one"])?;
        assert_eq!(diff_stat(root).and_then(|d| d.words()), None, "clean");
        std::fs::write(root.join("money.ts"), "a\nc\n")?;
        std::fs::create_dir(root.join("src"))?;
        std::fs::write(root.join("src/new.rs"), "x\ny\nz")?;
        let words = diff_stat(&root.join("src")).and_then(|d| d.words());
        assert_eq!(words.as_deref(), Some("2 files changed +4 \u{2212}1"));
        Ok(())
    }
}
