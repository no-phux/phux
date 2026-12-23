//! The train's one step: tag a green bump, or open and arm the next.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::{
    BRANCH, GREEN_SEARCH, LOCK, MANIFEST, NEWS, NOTES, PATHS, PRIOR_FAILURES, STALE_SECONDS,
    STUCK_SECONDS, Shell, WORKFLOW_FILE, already_reported, bump, news, next_version, notes,
    shippable, stale_line, stuck_exit, stuck_line,
};
use crate::feed::{TAG_PREFIX, cargo_version};

/// One run of the train: the shell it drives, the checkout it edits, the
/// environment it reads and the clock.
pub(crate) struct Train<'a> {
    pub(crate) sh: &'a mut dyn Shell,
    pub(crate) root: PathBuf,
    pub(crate) env: HashMap<String, String>,
    pub(crate) now: i64,
    /// What it printed, in order (also on stdout).
    pub(crate) printed: Vec<String>,
}

impl Train<'_> {
    fn print(&mut self, line: impl Into<String>) {
        let line = line.into();
        println!("{line}");
        self.printed.push(line);
    }

    fn env(&self, key: &str) -> Option<&str> {
        self.env
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    fn read(&self, relative: &str) -> Result<String> {
        let path = self.root.join(relative);
        std::fs::read_to_string(&path).with_context(|| path.display().to_string())
    }

    fn write(&self, relative: &str, text: &str) -> Result<()> {
        let path = self.root.join(relative);
        std::fs::write(&path, text).with_context(|| path.display().to_string())
    }

    fn record_summary(&self, text: &str) -> Result<()> {
        let Some(path) = self.env("GITHUB_STEP_SUMMARY") else {
            return Ok(());
        };
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?;
        writeln!(file, "{}", text.strip_suffix('\n').unwrap_or(text))?;
        Ok(())
    }

    /// Failed-step logs of recent rune-auto-release runs, newest first;
    /// `None` when that list cannot be read, so the caller still alerts.
    fn prior_failure_logs(&mut self, sha: &str) -> Result<Option<Vec<String>>> {
        let repo = self.env("GITHUB_REPOSITORY").unwrap_or("").to_owned();
        if repo.is_empty() || (self.env("GH_TOKEN").is_none() && self.env("GITHUB_TOKEN").is_none())
        {
            return Ok(None);
        }
        let endpoint = format!(
            "repos/{repo}/actions/workflows/{WORKFLOW_FILE}/runs?status=failure&per_page={PRIOR_FAILURES}"
        );
        let listed = self
            .sh
            .run(&["gh", "api", &endpoint, "--jq", ".workflow_runs[].id"])?;
        if listed.code != 0 {
            let detail = listed.stderr.trim();
            self.print(if detail.is_empty() {
                "could not list rune-auto-release runs"
            } else {
                detail
            });
            return Ok(None);
        }
        let current = self.env("GITHUB_RUN_ID").unwrap_or("").to_owned();
        let needle = format!("ci is not green on {sha}");
        let (mut logs, mut unreadable) = (Vec::new(), false);
        for run_id in listed.stdout.split_whitespace().filter(|id| *id != current) {
            let viewed =
                self.sh
                    .run(&["gh", "run", "view", run_id, "--repo", &repo, "--log-failed"])?;
            if viewed.code != 0 {
                unreadable = true;
                let detail = if viewed.stderr.is_empty() {
                    &viewed.stdout
                } else {
                    &viewed.stderr
                };
                if !detail.trim().is_empty() {
                    self.print(detail.trim());
                }
                continue;
            }
            let found = viewed.stdout.contains(&needle);
            logs.push(viewed.stdout);
            if found {
                break;
            }
        }
        // A 403 (or any log-read failure) with no stuck line still alerts.
        if unreadable && !already_reported(&logs, sha) {
            self.print("could not read rune-auto-release failure logs; reporting this one");
            return Ok(None);
        }
        Ok(Some(logs))
    }

    pub(crate) fn tag_step(&mut self, version: &str) -> Result<u8> {
        let tag = format!("{TAG_PREFIX}{version}");
        let sha = self.sh.out(&[
            "git",
            "log",
            "-1",
            "--format=%H",
            "-G",
            "^version = ",
            "--",
            MANIFEST,
        ])?;
        if let Some(green) = self.green_release_commit(&sha)? {
            self.sh.out(&["git", "tag", &tag, &green])?;
            self.sh
                .out(&["git", "push", "origin", &format!("refs/tags/{tag}")])?;
            self.print(format!("tagged {tag} at {green}"));
            return Ok(0);
        }
        let committed: i64 = self
            .sh
            .out(&["git", "show", "-s", "--format=%ct", &sha])?
            .parse()?;
        let age = self.now - committed;
        if age <= STUCK_SECONDS {
            self.print(format!("{tag}: waiting for ci on {sha}"));
            return Ok(0);
        }
        let line = stuck_line(&tag, &sha, age);
        let logs = self.prior_failure_logs(&sha)?;
        if logs.is_none() {
            self.print("could not read earlier rune-auto-release failures; reporting this one");
        }
        if stuck_exit(age, &sha, logs.as_deref()) == 0 {
            self.print(format!("{line}; already reported"));
            self.record_summary(&format!(
                "{line}. Already reported for this SHA; not failing again."
            ))?;
            return Ok(0);
        }
        self.print(line);
        Ok(1)
    }

    /// The bump commit if it is green, else the oldest green commit after it
    /// on main. Every later commit still carries the bump's version, and a
    /// bump that merged red can never go green itself.
    fn green_release_commit(&mut self, bump: &str) -> Result<Option<String>> {
        let range = format!("{bump}..HEAD");
        let later = self
            .sh
            .out(&["git", "rev-list", "--reverse", "--first-parent", &range])?;
        let candidates = std::iter::once(bump).chain(later.split_whitespace());
        for sha in candidates.take(GREEN_SEARCH) {
            let green = self.sh.run(&["bun", "tools/main.ts", "ci-green", sha])?;
            if green.code == 0 {
                return Ok(Some(sha.to_owned()));
            }
        }
        Ok(None)
    }

    /// Find the same-repository bump; never arm a fork's matching branch.
    pub(crate) fn open_bump_pr(&mut self) -> Result<Option<Value>> {
        let command = [
            "gh",
            "pr",
            "list",
            "--base",
            "main",
            "--head",
            BRANCH,
            "--state",
            "open",
            "--json",
            "number,isDraft,headRefOid,isCrossRepository",
        ];
        let done = self.sh.run(&command)?;
        let stdout = done.stdout.trim();
        if done.code != 0 || stdout.is_empty() {
            let shown = match (stdout.is_empty(), done.stdout.is_empty()) {
                (false, _) => format!("stdout: {stdout}"),
                (true, true) => "stdout was empty".to_owned(),
                (true, false) => format!("stdout was whitespace: {:?}", done.stdout),
            };
            bail!(
                "{} exited {}; stderr: {}; {shown}",
                command.join(" "),
                done.code,
                done.stderr.trim()
            );
        }
        let prs: Vec<Value> = serde_json::from_str(stdout)
            .with_context(|| format!("gh pr list did not return a JSON array: {stdout}"))?;
        for pr in prs {
            let cross = pr.get("isCrossRepository").and_then(Value::as_bool);
            match cross {
                None => bail!("gh pr list returned an unsupported repository identity"),
                Some(false) => return Ok(Some(pr)),
                Some(true) => {}
            }
        }
        Ok(None)
    }

    fn arm_bump_pr(&mut self, pr: &str) -> Result<u8> {
        self.sh.out(&["gh", "pr", "ready", pr])?;
        self.print(format!(
            "the {BRANCH} PR is armed; waiting for genuine post-ready ci"
        ));
        Ok(0)
    }

    /// Arm once, then consume the shared read-only guard before auto-merge.
    pub(crate) fn reconcile_bump_pr(&mut self, pr: &Value) -> Result<u8> {
        let number = match &pr["number"] {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        if pr["isDraft"] == true {
            return self.arm_bump_pr(&number);
        }
        let head = pr["headRefOid"]
            .as_str()
            .context("the bump PR has no head")?
            .to_owned();
        let gate = self
            .sh
            .run(&["bun", "tools/main.ts", "pr-ready-ci", &number, &head])?;
        if gate.code != 0 {
            self.print(format!("{}{}", gate.stdout, gate.stderr).trim());
            return self.refused(&number, &head);
        }
        let view = self.sh.out(&[
            "gh",
            "pr",
            "view",
            &number,
            "--json",
            "state,isDraft,headRefOid",
        ])?;
        let current: Value = serde_json::from_str(&view)?;
        let same = current["state"] == "OPEN"
            && current["isDraft"] == false
            && current["headRefOid"] == head.as_str();
        if !same {
            self.print(format!(
                "the {BRANCH} PR changed after the guard; leaving it alone"
            ));
            return Ok(0);
        }
        self.sh.out(&[
            "gh",
            "pr",
            "merge",
            &number,
            "--auto",
            "--squash",
            "--match-head-commit",
            &head,
        ])?;
        self.print(format!(
            "the {BRANCH} PR: exact-head post-ready ci passed; auto-merge enabled"
        ));
        Ok(0)
    }

    /// A bump the guard refused: wait while its head is young, else rebuild
    /// it on main. A head that old has failed, cancelled or lost its ci, and
    /// nothing else would ever move it.
    fn refused(&mut self, number: &str, head: &str) -> Result<u8> {
        let waiting = format!(
            "the {BRANCH} PR: guard did not authorize auto-merge; inspect pending or failed checks"
        );
        self.sh.out(&["git", "fetch", "-q", "origin", BRANCH])?;
        let committed: i64 = self
            .sh
            .out(&["git", "show", "-s", "--format=%ct", head])?
            .parse()?;
        let age = self.now - committed;
        if age <= STALE_SECONDS {
            self.print(waiting);
            return Ok(0);
        }
        let version = cargo_version(&self.read(MANIFEST)?)
            .context("Cargo.toml has no version")?
            .to_owned();
        let Some((title, body)) = self.push_bump(&version)? else {
            self.print(stale_line(head, age));
            return Ok(1);
        };
        self.sh.out(&[
            "gh", "pr", "edit", number, "--title", &title, "--body", &body,
        ])?;
        self.print(format!("{}; rebuilt it on main", stale_line(head, age)));
        Ok(1)
    }

    /// Commit the next bump on top of this checkout and force-push it to
    /// the release branch; `None` when nothing shippable changed.
    fn push_bump(&mut self, version: &str) -> Result<Option<(String, String)>> {
        let previous = format!("{TAG_PREFIX}{version}");
        let range = format!("{previous}..HEAD");
        let log = self
            .sh
            .out(&[&["git", "log", "--format=%s", &range, "--"], PATHS].concat())?;
        let changes = shippable(&log.lines().collect::<Vec<_>>());
        if changes.is_empty() {
            self.print(format!("nothing to ship since {previous}"));
            return Ok(None);
        }
        let new = next_version(version)?;
        let (manifest, lock) = bump(&self.read(MANIFEST)?, &self.read(LOCK)?, &new)?;
        self.write(MANIFEST, &manifest)?;
        self.write(LOCK, &lock)?;
        let since = match version.split_once("-alpha.") {
            Some((_, n)) => format!("alpha.{n}"),
            None => version.to_owned(),
        };
        self.write(NOTES, &notes(&new, &since, &changes))?;
        let today = time::OffsetDateTime::from_unix_timestamp(self.now)?
            .date()
            .to_string();
        let feed = news(&self.read(NEWS)?, &new, &today, &changes)?;
        self.write(NEWS, &feed)?;
        let title = format!("chore(rune): release {new}");
        self.sh.out(&["git", "switch", "-C", BRANCH])?;
        self.sh.out(&["git", "commit", "-qam", &title])?;
        self.sh.out(&["git", "push", "-f", "origin", BRANCH])?;
        let body = format!(
            "Cut by rune-auto-release.yml. Merging tags it once ci is green.\n\n{}",
            self.read(NOTES)?
        );
        Ok(Some((title, body)))
    }

    pub(crate) fn bump_step(&mut self, version: &str) -> Result<u8> {
        if let Some(pr) = self.open_bump_pr()? {
            return self.reconcile_bump_pr(&pr);
        }
        if self.env("RUNE_RELEASE_TAG_ONLY").is_some() {
            return Ok(0);
        }
        let Some((title, body)) = self.push_bump(version)? else {
            return Ok(0);
        };
        let create = [
            "gh", "pr", "create", "--draft", "--base", "main", "--head", BRANCH,
        ];
        self.sh
            .out(&[&create[..], &["--title", &title, "--body", &body]].concat())?;
        self.print(format!("opened {title}"));
        self.arm_bump_pr(BRANCH)
    }

    pub(crate) fn step(&mut self) -> Result<u8> {
        let manifest = self.read(MANIFEST)?;
        let version = cargo_version(&manifest)
            .context("Cargo.toml has no version")?
            .to_owned();
        if self
            .sh
            .out(&["git", "tag", "-l", &format!("{TAG_PREFIX}{version}")])?
            .is_empty()
        {
            return self.tag_step(&version);
        }
        self.bump_step(&version)
    }
}
