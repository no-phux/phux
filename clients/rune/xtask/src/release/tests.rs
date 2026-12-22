//! The release train (was `scripts/test_release.py` and `test_release_open.py`).

mod lookup;

use std::collections::VecDeque;

use std::collections::HashMap;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::*;

const SHA: &str = "3bbef2bd820c1c16118c96d0d2e6fa2c216149c6";
const OTHER: &str = "e2f9f3d69e3dd5a45105761c55b23de160dfbef8";

/// A scripted reply, as the Python tests' `sh` side effects.
#[derive(Debug, Clone)]
enum Reply {
    /// `sh(...)` returning this text (a check=True call's stdout).
    Out(&'static str),
    Text(String),
    /// A `CompletedProcess(code, stdout, stderr)`.
    Done(i32, &'static str, &'static str),
    /// `CalledProcessError`.
    Fail,
}

#[derive(Debug, Default)]
struct Fake {
    replies: VecDeque<Reply>,
    /// Each call's argv and whether it was `check=True`.
    calls: Vec<(Vec<String>, bool)>,
}

impl Fake {
    fn new(replies: Vec<Reply>) -> Self {
        Self {
            replies: replies.into(),
            calls: Vec::new(),
        }
    }

    fn next(&mut self, args: &[&str], check: bool) -> Reply {
        self.calls
            .push((args.iter().map(|s| (*s).to_owned()).collect(), check));
        self.replies.pop_front().unwrap_or(Reply::Out(""))
    }

    fn argv(&self) -> Vec<Vec<String>> {
        self.calls.iter().map(|(a, _)| a.clone()).collect()
    }
}

impl Shell for Fake {
    fn run(&mut self, args: &[&str]) -> Result<Done> {
        match self.next(args, false) {
            Reply::Out(s) => Ok(Done {
                code: 0,
                stdout: s.to_owned(),
                stderr: String::new(),
            }),
            Reply::Text(s) => Ok(Done {
                code: 0,
                stdout: s,
                stderr: String::new(),
            }),
            Reply::Done(code, out, err) => Ok(Done {
                code,
                stdout: out.to_owned(),
                stderr: err.to_owned(),
            }),
            Reply::Fail => Err(anyhow!("CalledProcessError")),
        }
    }

    fn out(&mut self, args: &[&str]) -> Result<String> {
        match self.next(args, true) {
            Reply::Out(s) => Ok(s.to_owned()),
            Reply::Text(s) => Ok(s),
            Reply::Done(0, out, _) => Ok(out.trim().to_owned()),
            Reply::Done(..) | Reply::Fail => Err(anyhow!("CalledProcessError")),
        }
    }
}

fn call(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}

fn train<'a>(sh: &'a mut Fake, root: &std::path::Path, tag_only: &str) -> Train<'a> {
    let env = HashMap::from([("RUNE_RELEASE_TAG_ONLY".to_owned(), tag_only.to_owned())]);
    Train {
        sh,
        root: root.to_path_buf(),
        env,
        now: 1_780_000_000,
        printed: Vec::new(),
    }
}

fn pr() -> Value {
    json!({ "number": 42, "headRefOid": SHA, "isDraft": false })
}

fn with(base: &Value, key: &str, value: impl Into<Value>) -> Value {
    let mut value_out = base.clone();
    value_out[key] = value.into();
    value_out
}

fn current() -> Value {
    json!({ "headRefOid": SHA, "isDraft": false, "state": "OPEN" })
}

fn guard() -> Vec<String> {
    call(&["bun", "tools/main.ts", "pr-ready-ci", "42", SHA])
}

fn view() -> Vec<String> {
    call(&[
        "gh",
        "pr",
        "view",
        "42",
        "--json",
        "state,isDraft,headRefOid",
    ])
}

fn merge() -> Vec<String> {
    call(&[
        "gh",
        "pr",
        "merge",
        "42",
        "--auto",
        "--squash",
        "--match-head-commit",
        SHA,
    ])
}

fn lookup_call() -> Vec<String> {
    call(&[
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
    ])
}

#[test]
fn next_version_counts_alphas_then_patches() {
    assert_eq!(next_version("0.1.0-alpha.19").unwrap(), "0.1.0-alpha.20");
    assert_eq!(next_version("0.1.0").unwrap(), "0.1.1");
    assert!(next_version("0.1.0-beta.1").is_err());
}

#[test]
fn only_user_visible_commits_ship() {
    let subjects = [
        "fix(rune): show an acp question raised before rune connected (#2070)",
        "chore(rune): release 0.1.0-alpha.19",
        "feat!: breaking thing",
        "test(rune): drop document (#2062)",
    ];
    assert_eq!(
        shippable(&subjects),
        [
            "Show an acp question raised before rune connected (#2070)",
            "Breaking thing"
        ]
    );
}

#[test]
fn notes_open_with_the_header_preflight_wants() {
    let text = notes("0.1.0-alpha.20", "alpha.19", &["One".to_owned()]);
    assert!(text.starts_with("**Phux app 0.1.0-alpha.20**: 1 change since alpha.19."));
}

#[test]
fn news_puts_the_release_on_top_of_the_bell() {
    let old = vec![json!({ "date": "2026-11-01", "title": "Old", "body": "Kept." }); NEWS_KEPT];
    let changes = ["Paint faster (#3010)".to_owned(), "Two".to_owned()];
    let feed = news(&json!(old).to_string(), "0.1.58", "2026-11-26", &changes).unwrap();
    let feed: Vec<Value> = serde_json::from_str(&feed).unwrap();
    assert_eq!(feed.len(), NEWS_KEPT);
    assert_eq!(
        feed[0],
        json!({ "date": "2026-11-26", "title": "Paint faster", "body": "In 0.1.58." })
    );
    assert_eq!(feed[1]["title"], "Two");
    assert_eq!(feed[2]["title"], "Old");
}

/// Changes about building and testing Rune stay out of the bell.
#[test]
fn news_leaves_internal_changes_out_of_the_bell() -> Result<()> {
    let changes = [
        "Skip file watchers in the isolated OpenCode simulator fixture",
        "Retain bounded native launch failure observations",
        "Require sustained simulator responsiveness before pairing (#3600)",
        "Clear the lint failures holding main red",
        "Make strict library rustdoc clean and gate it in rune-check",
        "Restore #3301, pin web-page origins",
        "Switch OpenCode conversations faster (#3500)",
    ]
    .map(str::to_owned);
    let feed = news("[]", "0.1.99", "2026-12-18", &changes)?;
    let feed: Vec<Value> = serde_json::from_str(&feed)?;
    let titles: Vec<_> = feed.iter().map(|item| item["title"].clone()).collect();
    assert_eq!(titles, [json!("Switch OpenCode conversations faster")]);
    Ok(())
}

#[test]
fn bump_rewrites_the_package_and_its_lock_entry_only() {
    let manifest =
        "[package]\nname = \"phux-rune\"\nversion = \"0.1.0-alpha.19\"\n[deps]\nversion = \"1\"\n";
    let lock = "name = \"other\"\nversion = \"1.0\"\n\nname = \"phux-rune\"\nversion = \"0.1.0-alpha.19\"\n";
    let (m, l) = bump(manifest, lock, "0.1.0-alpha.20").unwrap();
    assert!(m.contains("version = \"0.1.0-alpha.20\""));
    assert!(m.contains("version = \"1\""));
    assert!(l.contains("name = \"other\"\nversion = \"1.0\""));
    assert!(l.contains("name = \"phux-rune\"\nversion = \"0.1.0-alpha.20\""));
}

#[test]
fn stuck_line_is_what_later_runs_recognize() {
    let line = stuck_line("rune-v0.1.43", SHA, 7 * 3600);
    assert_eq!(
        line,
        format!("rune-v0.1.43: ci is not green on {SHA} after 7h; fix main, then rerun")
    );
    assert!(already_reported(&[line], SHA));
}

/// Whether a run past the deadline fails, given the history it can read.
#[test]
fn stuck_runs_fail_once_per_release_sha() {
    // The run head can move (main's tip) while the release SHA in the
    // line stays put. The line is the marker, not the head SHA.
    let reported = format!(
        "step\tOne step of the Rune train\trune-v0.1.43: ci is not green on {SHA} after 7h; fix main, then rerun\nhead {OTHER}\n"
    );
    let earlier_sha =
        format!("rune-v0.1.42: ci is not green on {OTHER} after 7h; fix main, then rerun\n");
    let unrelated = format!("CalledProcessError while pushing {SHA}\n");
    assert!(!already_reported(std::slice::from_ref(&earlier_sha), SHA));
    let late = STUCK_SECONDS + 1;
    let cases: [(i64, Option<&[String]>, u8); 7] = [
        (late, Some(std::slice::from_ref(&reported)), 0),
        (8 * 3600, Some(std::slice::from_ref(&reported)), 0),
        (late, Some(std::slice::from_ref(&earlier_sha)), 1),
        (late, Some(&[]), 1),
        (late, Some(std::slice::from_ref(&unrelated)), 1),
        // Unreadable history still fails once the deadline passes.
        (late, None, 1),
        (STUCK_SECONDS, None, 0),
    ];
    for (age, history, code) in cases {
        assert_eq!(stuck_exit(age, SHA, history), code, "{age} {history:?}");
    }
}

#[test]
fn draft_is_armed_once_without_guard_or_auto_merge() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = Fake::default();
    assert_eq!(
        train(&mut sh, dir.path(), "")
            .reconcile_bump_pr(&with(&pr(), "isDraft", true))
            .unwrap(),
        0
    );
    assert_eq!(sh.calls, [(call(&["gh", "pr", "ready", "42"]), true)]);
}

#[test]
fn pending_failed_or_unreadable_guard_never_enables_auto_merge() {
    let dir = tempfile::tempdir().unwrap();
    for code in [1, 2, 3] {
        let mut sh = Fake::new(vec![
            Reply::Done(code, "pending or failed", "detail"),
            Reply::Out(""),
            Reply::Text("1780000000".to_owned()),
        ]);
        let mut t = train(&mut sh, dir.path(), "1");
        assert_eq!(t.reconcile_bump_pr(&pr()).unwrap(), 0);
        assert!(t.printed.contains(&"pending or faileddetail".to_owned()));
        assert_eq!(sh.calls[0], (guard(), false));
        assert!(sh.argv()[1..].iter().all(|a| a[0] == "git"));
    }
}

fn refused_at(age: i64) -> Vec<Reply> {
    vec![
        Reply::Done(1, "ci.yml run is not completed successfully", ""),
        Reply::Out(""),
        Reply::Text((1_780_000_000 - age).to_string()),
    ]
}

#[test]
fn a_young_refused_head_waits_for_its_ci() {
    let dir = checkout();
    let mut sh = Fake::new(refused_at(STALE_SECONDS));
    assert_eq!(
        train(&mut sh, dir.path(), "")
            .reconcile_bump_pr(&pr())
            .unwrap(),
        0
    );
    assert_eq!(sh.calls.len(), 3);
}

#[test]
fn a_stale_refused_head_is_rebuilt_on_main_and_fails_the_run_once() {
    let dir = checkout();
    let mut sh = Fake::new(refused_at(STALE_SECONDS + 1));
    sh.replies.push_back(Reply::Out("fix(rune): paint"));
    let mut t = train(&mut sh, dir.path(), "");
    assert_eq!(t.reconcile_bump_pr(&pr()).unwrap(), 1);
    assert!(t.printed.last().unwrap().ends_with("rebuilt it on main"));
    let commands = sh.argv();
    assert!(commands.contains(&call(&["git", "push", "-f", "origin", BRANCH])));
    let edit = commands.last().unwrap();
    assert_eq!(edit[..4], ["gh", "pr", "edit", "42"]);
    assert!(edit.contains(&"chore(rune): release 0.1.2".to_owned()));
    assert!(!commands.iter().any(|a| a[..3] == ["gh", "pr", "merge"]));
    assert!(!commands.iter().any(|a| a[..3] == ["gh", "pr", "create"]));
}

#[test]
fn a_bump_that_merged_red_is_tagged_at_the_first_green_commit_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = Fake::new(vec![
        Reply::Out("aaa"),
        Reply::Out("bbb\nccc"),
        Reply::Done(1, "", "ci.yml is failure on main"),
        Reply::Done(0, "", ""),
    ]);
    let mut t = train(&mut sh, dir.path(), "1");
    assert_eq!(t.tag_step("0.1.2").ok(), Some(0));
    assert_eq!(t.printed, ["tagged rune-v0.1.2 at bbb"]);
    let commands = sh.argv();
    assert!(commands.contains(&call(&["git", "tag", "rune-v0.1.2", "bbb"])));
    assert!(!commands.contains(&call(&["bun", "tools/main.ts", "ci-green", "ccc"])));
}

#[test]
fn success_requeries_live_pr_and_binds_auto_merge_to_the_guarded_head() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = Fake::new(vec![
        Reply::Done(0, "", ""),
        Reply::Text(current().to_string()),
        Reply::Out(""),
    ]);
    assert_eq!(
        train(&mut sh, dir.path(), "")
            .reconcile_bump_pr(&pr())
            .unwrap(),
        0
    );
    assert_eq!(
        sh.calls,
        [(guard(), false), (view(), true), (merge(), true)]
    );
}

#[test]
fn later_polls_gate_an_armed_pr_without_rearming_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = Fake::new(vec![
        Reply::Out(""),
        Reply::Done(1, "pending", ""),
        Reply::Out(""),
        Reply::Text("1780000000".to_owned()),
        Reply::Done(0, "", ""),
        Reply::Text(current().to_string()),
        Reply::Out(""),
    ]);
    let mut t = train(&mut sh, dir.path(), "1");
    assert_eq!(
        t.reconcile_bump_pr(&with(&pr(), "isDraft", true)).unwrap(),
        0
    );
    assert_eq!(t.reconcile_bump_pr(&pr()).unwrap(), 0);
    assert_eq!(t.reconcile_bump_pr(&pr()).unwrap(), 0);
    let mut commands = sh.argv();
    commands.retain(|a| a[0] != "git");
    assert_eq!(
        commands,
        [
            call(&["gh", "pr", "ready", "42"]),
            guard(),
            guard(),
            view(),
            merge()
        ]
    );
}

#[test]
fn stale_head_current_draft_or_closed_pr_blocks_even_after_guard_success() {
    let dir = tempfile::tempdir().unwrap();
    let changes: [(&str, Value); 4] = [
        ("headRefOid", OTHER.into()),
        ("isDraft", true.into()),
        ("state", "CLOSED".into()),
        ("state", "MERGED".into()),
    ];
    for (key, value) in changes {
        let edited = with(&current(), key, value);
        let mut sh = Fake::new(vec![
            Reply::Done(0, "", ""),
            Reply::Text(edited.to_string()),
        ]);
        assert_eq!(
            train(&mut sh, dir.path(), "")
                .reconcile_bump_pr(&pr())
                .unwrap(),
            0
        );
        assert_eq!(sh.argv(), [guard(), view()], "{key}");
    }
}

#[test]
fn requery_error_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = Fake::new(vec![Reply::Done(0, "", ""), Reply::Fail]);
    assert!(
        train(&mut sh, dir.path(), "")
            .reconcile_bump_pr(&pr())
            .is_err()
    );
    assert_eq!(sh.argv(), [guard(), view()]);
}

fn listing(prs: &[Value]) -> Reply {
    Reply::Text(json!(prs).to_string())
}

#[test]
fn existing_bump_is_reconciled_before_tag_only_or_new_change_checks() {
    let dir = tempfile::tempdir().unwrap();
    for tag_only in ["", "1"] {
        let own = with(&with(&pr(), "isCrossRepository", false), "isDraft", true);
        let mut sh = Fake::new(vec![listing(&[own])]);
        assert_eq!(
            train(&mut sh, dir.path(), tag_only)
                .bump_step("0.1.1")
                .unwrap(),
            0
        );
        // The lookup, then only reconciliation: no change log, no bump.
        assert_eq!(
            sh.argv(),
            [lookup_call(), call(&["gh", "pr", "ready", "42"])],
            "{tag_only:?}"
        );
    }
}

#[test]
fn main_completion_without_existing_bump_never_opens_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut sh = Fake::new(vec![listing(&[])]);
    assert_eq!(
        train(&mut sh, dir.path(), "1").bump_step("0.1.1").unwrap(),
        0
    );
    assert_eq!(sh.argv(), [lookup_call()]);
}

fn checkout() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("clients/rune")).unwrap();
    let write = |name: &str, text: &str| {
        std::fs::write(dir.path().join("clients/rune").join(name), text).unwrap();
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"phux-rune\"\nversion = \"0.1.1\"\n",
    );
    write(
        "Cargo.lock",
        "[[package]]\nname = \"phux-rune\"\nversion = \"0.1.1\"\n",
    );
    write("news.json", "[]");
    write("RELEASE_NOTES.md", "**Phux app 0.1.1**\n");
    dir
}

#[test]
fn new_bump_is_created_as_draft_then_armed_without_auto_merge() {
    let dir = checkout();
    let mut sh = Fake::new(vec![listing(&[])]);
    sh.replies
        .extend(std::iter::repeat_n(Reply::Out("fix(rune): paint"), 8));
    assert_eq!(
        train(&mut sh, dir.path(), "").bump_step("0.1.1").unwrap(),
        0
    );
    let commands = sh.argv();
    let create = commands
        .iter()
        .find(|a| a[..3] == ["gh", "pr", "create"])
        .unwrap();
    assert!(create.contains(&"--draft".to_owned()));
    assert_eq!(
        commands.last().unwrap(),
        &call(&["gh", "pr", "ready", BRANCH])
    );
    assert!(!commands.iter().any(|a| a[..3] == ["gh", "pr", "merge"]));
    assert!(!commands.iter().any(|a| a[0] == "bun"));
    let manifest = std::fs::read_to_string(dir.path().join(MANIFEST)).unwrap();
    assert!(manifest.contains("version = \"0.1.2\""));
    let notes = std::fs::read_to_string(dir.path().join(NOTES)).unwrap();
    assert_eq!(
        notes,
        "**Phux app 0.1.2**: 1 change since 0.1.1.\n\n- Paint\n"
    );
}

#[test]
fn main_completion_reaches_existing_pr_reconciliation() {
    let dir = checkout();
    let own = with(&with(&pr(), "isCrossRepository", false), "isDraft", true);
    let mut sh = Fake::new(vec![Reply::Out("rune-v0.1.1"), listing(&[own])]);
    assert_eq!(train(&mut sh, dir.path(), "1").step().unwrap(), 0);
    assert_eq!(
        sh.argv(),
        [
            call(&["git", "tag", "-l", "rune-v0.1.1"]),
            lookup_call(),
            call(&["gh", "pr", "ready", "42"])
        ]
    );
}

#[test]
fn lookup_is_scoped_to_same_repository_open_main_bumps() {
    let dir = tempfile::tempdir().unwrap();
    let own = with(&pr(), "isCrossRepository", false);
    let mut sh = Fake::new(vec![listing(std::slice::from_ref(&own))]);
    assert_eq!(
        train(&mut sh, dir.path(), "").open_bump_pr().unwrap(),
        Some(own)
    );
    assert_eq!(sh.calls, [(lookup_call(), false)]);
}
