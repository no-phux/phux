//! Binary-level tests for `phux project link` / `unlink`: the link lands on
//! the session's own server as `project.link`, `phux ls --json` reports it
//! as `project_link`, and the CLI keeps the `--json` and exit-code contract
//! for a missing session and a pane target. Then the checkout a session
//! records, which decides whose session `phux worktree` opens and ends.

use crate::common;

use std::path::Path;

fn links(socket: &Path) -> Vec<(String, serde_json::Value)> {
    let doc = common::backstopped(socket, &["ls", "--json"]).json();
    doc["sessions"]
        .as_array()
        .expect("sessions array")
        .iter()
        .map(|s| {
            (
                s["name"].as_str().unwrap().to_owned(),
                s["project_link"].clone(),
            )
        })
        .collect()
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn project_link_sets_trims_reports_and_clears_the_link() {
    let dir = tempfile::tempdir().expect("tempdir");
    let socket = &dir.path().join("phux2.sock");
    let created = common::backstopped(socket, &["new", "--json", "-s", "work"]).json();
    let mut server = common::AutoSpawnedServer::new(crate::runner::phux_bin(), socket.clone());
    server.capture_pid();
    let pane = format!("@{}", created["terminal_id"].as_u64().expect("seed pane"));
    assert!(common::backstopped(socket, &["new", "--empty", "--json", "-s", "notes"]).success());

    let linked =
        common::backstopped(socket, &["project", "link", "notes", "  phux ", "--json"]).json();
    assert_eq!(linked["schema_version"], 1, "{linked}");
    assert_eq!(linked["verb"], "project link", "{linked}");
    assert_eq!(linked["session"], "notes", "{linked}");
    assert_eq!(linked["project"], "phux", "the name is trimmed: {linked}");
    assert!(linked["key"].as_str().is_some_and(|k| k.starts_with('^')));
    assert!(linked["revision"].as_u64().is_some(), "{linked}");
    assert_eq!(
        links(socket),
        [
            ("notes".to_owned(), serde_json::json!("phux")),
            ("work".to_owned(), serde_json::Value::Null),
        ]
    );

    let missing = common::backstopped(socket, &["project", "link", "gone", "phux", "--json"]);
    assert_eq!(missing.code, 1, "{missing:?}");
    assert_eq!(missing.json_error()["error"]["code"], "no_such_target");

    let on_pane = common::backstopped(socket, &["project", "link", &pane, "phux", "--json"]);
    assert_eq!(on_pane.code, 1, "{on_pane:?}");
    assert_eq!(on_pane.json_error()["error"]["code"], "wrong_resource_kind");

    let blank = common::backstopped(socket, &["project", "link", "notes", " ", "--json"]);
    assert_eq!(blank.code, 2, "{blank:?}");
    assert_eq!(blank.json_error()["error"]["code"], "invalid_argument");

    let unlinked = common::backstopped(socket, &["project", "unlink", "notes", "--json"]).json();
    assert_eq!(unlinked["verb"], "project unlink", "{unlinked}");
    assert_eq!(unlinked["project"], serde_json::Value::Null, "{unlinked}");
    assert!(links(socket).iter().all(|(_, link)| link.is_null()));

    drop(server);
    drop(dir);
}

/// A repository in `root/name`, with a linked worktree beside it called
/// `example`.
fn repo_with_worktree(root: &Path, name: &str) -> (String, String) {
    let repo = root.join(name).join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.email", "t@example.invalid"],
        vec!["config", "user.name", "phux test"],
        vec!["commit", "-q", "--allow-empty", "-m", "seed"],
        vec!["worktree", "add", "-q", "-b", "example", "../example"],
    ] {
        let mut git = std::process::Command::new("git");
        let done = git.current_dir(&repo).args(&args).status().unwrap();
        assert!(done.success(), "git {args:?}");
    }
    let text = |path: std::path::PathBuf| path.to_string_lossy().into_owned();
    (text(repo), text(root.join(name).join("example")))
}

fn worktree(server: &common::ServerGuard, args: &[&str]) -> common::Out {
    let args = [&["worktree"], args].concat();
    common::Out::of(&mut server.cmd_global(&args))
}

fn session_names(server: &common::ServerGuard) -> Vec<String> {
    let names = links(&server.socket).into_iter().map(|(name, _)| name);
    names.filter(|name| name != "work").collect()
}

/// Two repositories each have a worktree called `example`. Neither opening
/// nor removing one reaches the session of the other.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn worktree_commands_leave_another_repositorys_session_alone() {
    let server = common::ServerGuard::start("wtname");
    let dir = tempfile::tempdir().unwrap();
    let (repo_a, tree_a) = repo_with_worktree(dir.path(), "a");
    let (repo_b, tree_b) = repo_with_worktree(dir.path(), "b");
    let opened = worktree(&server, &["open", &tree_b, "--repo", &repo_b, "--json"]).json();
    assert_eq!(opened["session"], "example");

    let refused = worktree(&server, &["open", &tree_a, "--repo", &repo_a, "--json"]);
    assert_eq!(refused.code, 1, "{refused:?}");
    let listed = worktree(&server, &["list", &repo_a, "--json"]).json();
    let rows = listed["worktrees"].as_array().unwrap();
    assert!(rows.iter().all(|row| row["bound"] == false), "{listed}");

    let removed = worktree(&server, &["remove", &tree_a, "--repo", &repo_a, "--json"]).json();
    assert_eq!(removed["killed_session"], false, "{removed}");
    assert_eq!(removed["left_running"], serde_json::json!(["example"]));
    assert!(!Path::new(&tree_a).exists());
    assert_eq!(session_names(&server), ["example"], "b's session runs on");

    let removed = worktree(&server, &["remove", &tree_b, "--repo", &repo_b, "--json"]).json();
    assert_eq!(removed["killed_session"], true, "{removed}");
    assert_eq!(removed["left_running"], serde_json::json!([]));
    assert!(session_names(&server).is_empty());
}

/// A same-named session that cannot be shown to be another's stops the
/// removal: its shell may well sit in this folder. `--force` removes the
/// folder, leaves the session and says so.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_session_that_may_be_the_worktrees_stops_its_removal() {
    let server = common::ServerGuard::start("wtmaybe");
    let dir = tempfile::tempdir().unwrap();
    for moved in [true, false] {
        let (repo, tree) = repo_with_worktree(dir.path(), if moved { "a" } else { "b" });
        let mut at = tree.clone();
        if moved {
            assert!(worktree(&server, &["open", &tree, "--repo", &repo]).success());
            at = tree.replace("/a/example", "/a/sub/example");
            std::fs::create_dir(dir.path().join("a/sub")).unwrap();
            let mut git = std::process::Command::new("git");
            git.current_dir(&repo)
                .args(["worktree", "move", &tree, &at]);
            assert!(git.status().unwrap().success());
            let again = worktree(&server, &["open", &at, "--repo", &repo]);
            assert!(again.success(), "{again:?}");
        } else {
            let elsewhere = dir.path().to_str().unwrap();
            server.success(&["new", "--json", "-s", "example", "--cwd", elsewhere]);
        }
        let remove = ["remove", &at, "--repo", &repo, "--json"];
        let refused = worktree(&server, &remove);
        assert_eq!(refused.code, 1, "{refused:?}");
        assert!(refused.stderr.contains("example"), "{refused:?}");
        assert!(Path::new(&at).exists());

        let removed = worktree(&server, &[&remove[..], &["--force"]].concat()).json();
        assert_eq!(removed["killed_session"], false, "{removed}");
        assert_eq!(removed["left_running"], serde_json::json!(["example"]));
        assert_eq!(session_names(&server), ["example"]);
        server.success(&["kill", "--yes", "example"]);
    }
}

/// A session `worktree new` or `open` made is the worktree's own under any
/// name, so removing the worktree ends it. One that merely started there may
/// be for more: ending it takes `--end-session`, which keeps uncommitted work.
/// With two of them it is not clear what to end, so nothing is.
#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn removing_a_worktree_ends_its_own_session_and_asks_about_others() {
    let server = common::ServerGuard::start("wtother");
    let dir = tempfile::tempdir().unwrap();
    let (repo, tree) = repo_with_worktree(dir.path(), "a");
    let named = ["new", "two", "-s", "mine", "--repo", &repo, "--json"];
    let two = worktree(&server, &named).json();
    let two = two["path"].as_str().unwrap();
    let removed = worktree(&server, &["remove", two, "--repo", &repo, "--json"]).json();
    assert_eq!(removed["session"], "mine", "{removed}");
    assert_eq!(removed["killed_session"], true, "{removed}");

    let open = ["open", &tree, "--repo", &repo, "--json"];
    worktree(&server, &open).json();
    server.success(&["rename", "example", "other"]);
    assert_eq!(worktree(&server, &open).json()["session"], "other");
    assert_eq!(session_names(&server), ["other"]);
    server.success(&["new", "--json", "-s", "second", "--cwd", &tree]);
    let remove = ["remove", &tree, "--repo", &repo, "--json"];
    let with = |flags: &[&str]| worktree(&server, &[&remove[..], flags].concat());
    assert_eq!(with(&["--force"]).code, 1, "two sessions");
    assert_eq!(session_names(&server), ["other", "second"]);
    server.success(&["kill", "--yes", "other"]);

    let refused = with(&[]);
    assert_eq!(refused.code, 1, "{refused:?}");
    assert!(refused.stderr.contains("second"), "{refused:?}");
    std::fs::write(Path::new(&tree).join("work.txt"), "unsaved").unwrap();
    assert_eq!(with(&["--discard-changes"]).code, 1, "not the session");
    let refused = with(&["--end-session"]);
    assert_eq!(refused.code, 1, "{refused:?}");
    assert!(refused.stderr.contains("untracked"), "{refused:?}");
    assert_eq!(session_names(&server), ["second"], "nothing ended yet");
    assert!(Path::new(&tree).exists());

    std::fs::remove_file(Path::new(&tree).join("work.txt")).unwrap();
    let removed = with(&["--end-session"]).json();
    assert_eq!(removed["session"], "second", "{removed}");
    assert_eq!(removed["killed_session"], true, "{removed}");
    assert!(session_names(&server).is_empty());
}
