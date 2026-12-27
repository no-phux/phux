//! `phux agent hook-recap TARGET`: when a Claude turn stops, write the
//! pane's `phux.recap/v1` record from the hook payload on stdin: the turn's
//! last assistant message (as `hook-transcript` reads it) and `git diff
//! --numstat HEAD` of the payload's `cwd`, untracked files included. Runs
//! on the host, where the working directory is; clients only show it.
//!
//! Never fails: a hook must not break Claude, so every problem exits 0.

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
