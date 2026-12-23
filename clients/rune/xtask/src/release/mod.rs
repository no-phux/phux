//! Cut the next Rune release with no human: rune-auto-release.yml runs this.
//!
//! ```text
//! cargo xtask release                           one step of the train, from a main checkout
//! RUNE_RELEASE_TAG_ONLY=1 cargo xtask release   tag or reconcile, never open a new bump
//! ```
//!
//! Each run does at most one step. If Cargo.toml names a version with no
//! tag yet, it tags the commit that set it once that commit's push ci is
//! green, and rune-client.yml takes it from there. Otherwise, if
//! feat/fix/perf commits touched clients/rune since the last tag, it opens
//! the next patch bump PR with generated notes and marks it ready. Later
//! runs enable auto-merge only after pr-ready-ci authorizes its exact head.
//! A run of any trigger that finds that head refused and more than three hours
//! old rebuilds the bump on main's tip and fails once, so a bump cut on a
//! red main cannot sit unmerged for good.
//! Anything else is a no-op.
//!
//! A release SHA that is still not green after six hours fails the run
//! once. A later run that already finds that line in this workflow's failed
//! logs exits 0. The workflow's head SHA is main's tip and is not the
//! marker: it moves while the release SHA stays put.

#[cfg(test)]
mod tests;
mod train;

use std::process::Command;

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::{Value, json};

use crate::feed::parse_version;
pub(crate) use train::Train;

const MANIFEST: &str = "clients/rune/Cargo.toml";
const LOCK: &str = "clients/rune/Cargo.lock";
const NOTES: &str = "clients/rune/RELEASE_NOTES.md";
const NEWS: &str = "clients/rune/news.json";
// ponytail: the bell shows the newest notes only; older ones live in git.
const NEWS_KEPT: usize = 80;
const BRANCH: &str = "rune-release/next";
// ponytail: only commits under clients/rune count, not the shared crates
// Rune builds from; route through tools/src/routing if that misses releases.
const PATHS: &[&str] = &["clients/rune"];
const STUCK_SECONDS: i64 = 6 * 3600;
/// A refused bump head older than this is rebuilt on main: ci finishes well
/// inside it, so an older head is failed, cancelled or never ran.
const STALE_SECONDS: i64 = 3 * 3600;
/// How many commits from the bump onward the tag step asks ci about.
const GREEN_SEARCH: usize = 60;
const PRIOR_FAILURES: u32 = 20;
const WORKFLOW_FILE: &str = "rune-auto-release.yml";

/// A finished command, whatever its status.
#[derive(Debug)]
pub(crate) struct Done {
    pub(crate) code: i32,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// Runs a command and captures its output: the seam the tests script.
pub(crate) trait Shell {
    fn run(&mut self, args: &[&str]) -> Result<Done>;

    /// Stdout, trimmed, or an error on a nonzero status.
    fn out(&mut self, args: &[&str]) -> Result<String> {
        let done = self.run(args)?;
        if done.code != 0 {
            bail!("{args:?} exited {}\n{}", done.code, done.stderr.trim());
        }
        Ok(done.stdout.trim().to_owned())
    }
}

/// The real commands on PATH; with `env`, in exactly that environment.
#[derive(Debug, Default)]
pub(crate) struct System {
    pub(crate) env: Option<Vec<(String, String)>>,
}

impl Shell for System {
    fn run(&mut self, args: &[&str]) -> Result<Done> {
        let (program, rest) = args.split_first().context("an empty command")?;
        let mut command = Command::new(program);
        command.args(rest);
        if let Some(env) = &self.env {
            command.env_clear().envs(env.iter().cloned());
        }
        let output = command.output().with_context(|| program.to_string())?;
        Ok(Done {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

fn next_version(version: &str) -> Result<String> {
    let (major, minor, patch, alpha) =
        parse_version(version).with_context(|| format!("clients can't read {version}"))?;
    Ok(alpha.map_or_else(
        || format!("{major}.{minor}.{}", patch + 1),
        |alpha| format!("{major}.{minor}.{patch}-alpha.{}", alpha + 1),
    ))
}

/// What users would notice, as note lines: feat, fix and perf only.
fn shippable(subjects: &[&str]) -> Vec<String> {
    let pattern = Regex::new(r"^(feat|fix|perf)(\([^)]*\))?!?: (.+)$").ok();
    let pattern = pattern.as_ref();
    subjects
        .iter()
        .filter_map(|s| Some(pattern?.captures(s)?.get(3)?.as_str()))
        .map(|text| {
            let mut chars = text.chars();
            chars
                .next()
                .map(char::to_uppercase)
                .into_iter()
                .flatten()
                .chain(chars)
                .collect()
        })
        .collect()
}

fn notes(version: &str, previous: &str, changes: &[String]) -> String {
    let lines: Vec<String> = changes.iter().map(|c| format!("- {c}")).collect();
    let plural = if changes.len() == 1 { "" } else { "s" };
    let count = changes.len();
    format!(
        "**Phux app {version}**: {count} change{plural} since {previous}.\n\n{}\n",
        lines.join("\n")
    )
}

/// Words a change about building, testing or qualifying Rune uses, never
/// one a customer would notice; and a PR number, which means nothing to one.
// ponytail: a word list over the subject; a commit trailer that marks a
// change internal is the upgrade if this keeps letting some through.
const INTERNAL: &str = r"(?i)\b(simulators?|fixtures?|tests?|ci|clippy|lints?|harness|flaky|flakes|xtask|cargo|rustdoc|qualification|unsafe code|reconcile|observations?|builds? clean)\b|#\d";

/// The bell's feed (news.json) with this release's changes on top. The
/// release notes keep every change; the bell leaves out internal ones.
fn news(feed: &str, version: &str, date: &str, changes: &[String]) -> Result<String> {
    let number = Regex::new(r" \(#\d+\)$")?;
    let internal = Regex::new(INTERNAL)?;
    let mut items: Vec<Value> = changes
        .iter()
        .map(|c| number.replace(c, ""))
        .filter(|title| !internal.is_match(title))
        .map(|title| json!({"date": date, "title": title, "body": format!("In {version}.")}))
        .collect();
    let old: Vec<Value> = serde_json::from_str(feed).context("news.json is not a list")?;
    items.extend(old);
    items.truncate(NEWS_KEPT);
    Ok(serde_json::to_string_pretty(&items)? + "\n")
}

/// Cargo.toml's first `version = "..."` line, and Cargo.lock's phux-rune entry.
fn bump(manifest: &str, lock: &str, version: &str) -> Result<(String, String)> {
    let line = Regex::new(r#"(?m)^version = ".*"$"#)?;
    let manifest = line.replace(manifest, format!("version = \"{version}\"").as_str());
    let entry = Regex::new(r#"(name = "phux-rune"\nversion = )".*""#)?;
    if !entry.is_match(lock) {
        bail!("Cargo.lock has no phux-rune entry");
    }
    let lock = entry.replace(lock, format!("${{1}}\"{version}\"").as_str());
    Ok((manifest.into_owned(), lock.into_owned()))
}

fn stuck_line(tag: &str, sha: &str, age: i64) -> String {
    format!(
        "{tag}: ci is not green on {sha} after {}h; fix main, then rerun",
        age / 3600
    )
}

fn stale_line(head: &str, age: i64) -> String {
    format!(
        "the {BRANCH} PR: head {head} is {}h old and still not mergeable",
        age / 3600
    )
}

/// True when a failed-step log already contains the stuck line for `sha`.
fn already_reported(logs: &[String], sha: &str) -> bool {
    let needle = format!("ci is not green on {sha}");
    logs.iter().any(|log| log.contains(&needle))
}

/// Exit status once ci is not green. `logs: None` means the run list or its
/// failed-step logs could not be read (a 403 included): that still fails,
/// so a permission error cannot hide the alert.
fn stuck_exit(age: i64, sha: &str, logs: Option<&[String]>) -> u8 {
    match logs {
        _ if age <= STUCK_SECONDS => 0,
        Some(logs) if already_reported(logs, sha) => 0,
        _ => 1,
    }
}

pub(crate) fn main(args: &[String]) -> Result<u8> {
    if !args.is_empty() {
        bail!(crate::cli::Usage("usage: cargo xtask release"));
    }
    Train {
        sh: &mut System::default(),
        root: std::env::current_dir()?,
        env: std::env::vars().collect(),
        now: time::OffsetDateTime::now_utc().unix_timestamp(),
        printed: Vec::new(),
    }
    .step()
}
