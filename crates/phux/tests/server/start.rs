//! `launch`, `relaunch`, `reopen` and `worktree`.

use std::fs;
use std::process::Command;

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::CloseTarget;

use crate::cli::{phux, with};
use crate::client::Client;
use crate::life::{command, made, session};
use crate::server::{Server, until};

fn plugin(server: &Server) {
    let home = server.home.path();
    let root = home.join("plugin");
    fs::create_dir_all(root.join("integrations")).unwrap();
    fs::write(
        root.join("phux-plugin.toml"),
        "id = \"test-launch\"\nname = \"Test\"\nversion = \"0.0.1\"\nmin_phux_version = \"0.0.1\"\n",
    )
    .unwrap();
    fs::write(
        root.join("integrations/echo.toml"),
        "id = \"echo\"\ndisplay_name = \"Echo\"\n\n[launch]\ncommand = [\"/bin/sh\", \"-c\", \
         \"echo from-the-template > launched.txt\"]\nworking_directory = \"workspace\"\n",
    )
    .unwrap();
    let config = home.join(".config/phux");
    fs::create_dir_all(&config).unwrap();
    let manifest = root.join("phux-plugin.toml");
    fs::write(
        config.join("config.toml"),
        format!(
            "[[plugins]]\nmanifest = \"{}\"\nenabled = true\n",
            manifest.display()
        ),
    )
    .unwrap();
}

#[test]
fn a_template_from_the_config_makes_a_block() {
    let server = Server::new();
    plugin(&server);
    let printed = phux(&server, &["launch", "--print", "echo"]);
    assert_eq!(printed.code, Some(0), "{printed:?}");
    assert!(printed.out.contains("/bin/sh"), "{printed:?}");

    let plain = phux(&server, &["launch", "echo"]);
    assert_eq!(plain.code, Some(0), "{plain:?}");
    assert!(plain.out.starts_with('@'), "{plain:?}");
    let mark = server.home.path().join("launched.txt");
    until("the template ran", || fs::read_to_string(&mark).ok());
    assert_eq!(
        fs::read_to_string(&mark).unwrap().trim(),
        "from-the-template"
    );

    let made = phux(&server, &["launch", "--json", "echo", "--", "again"]).json();
    assert_eq!(made["integration"], "echo");
    assert_eq!(made["plugin"], "test-launch");
    assert_eq!(made["argv"][3], "again");
    assert!(made["terminal_id"].is_number(), "{made}");

    let missing = phux(&server, &["launch", "--json", "no-such"]).refusal();
    assert_eq!(missing.0, "unknown_integration");
    for none in [
        &["launch", "--json"][..],
        &["launch", "--json", "--", "--model"],
    ] {
        assert_eq!(phux(&server, none).refusal().0, "usage_error");
    }
}

fn ended(server: &Server, session: &str, at: &str) {
    until("it ended", || {
        let listed = phux(server, &["ls", "--json", session]).json();
        let blocks = listed["blocks"].as_array()?;
        let block = blocks.iter().find(|block| block["at"] == at)?;
        (block["state"] == "ended").then_some(())
    });
}

#[test]
fn a_block_runs_again_when_it_has_ended() {
    let server = Server::new();
    let shell = with(&server, "work", &["/bin/sh"]);
    let running = phux(&server, &["relaunch", "--json", &shell]).refusal();
    assert_eq!(running.1.as_deref(), Some("still_running"));
    let cat = with(&server, "other", &["cat"]);
    let busy = phux(&server, &["relaunch", "--json", &cat]);
    assert_eq!(busy.refusal().1.as_deref(), Some("still_running"));
    assert!(busy.err.contains(&format!("{cat} may still")), "{busy:?}");

    let spawn = ["spawn", "--retain", "--session", "work", "--"];
    let plain = phux(&server, &[&spawn[..], &["/bin/sh"]].concat());
    assert_eq!(plain.code, Some(0), "{plain:?}");
    let at = plain.out.trim();
    let left = || {
        let typed = phux(&server, &["send-keys", at, "exit", "Enter"]);
        assert_eq!(typed.code, Some(0), "{typed:?}");
        ended(&server, "work", at);
    };
    left();
    let again = phux(&server, &["relaunch", at]);
    assert_eq!(again.code, Some(0), "{again:?}");
    assert!(again.out.contains(at), "{again:?}");

    left();
    let told = phux(&server, &["relaunch", "--json", at]).json();
    assert_eq!(told["verb"], "relaunch");
    assert_eq!(told["terminal_id"], at);
    assert!(told["key"].as_str().unwrap().starts_with('^'));

    // A command is not a shell: a person says yes to it, at a terminal.
    let command = phux(&server, &[&spawn[..], &["true"]].concat());
    let at = command.out.trim();
    ended(&server, "work", at);
    for how in [vec![at], vec![at, "--approve-raw"]] {
        let asks = phux(&server, &[&["relaunch", "--json"], &how[..]].concat());
        assert_eq!(asks.code, Some(2), "{asks:?}");
        assert_eq!(asks.refusal().0, "confirmation_required");
    }
}

#[test]
fn a_kept_close_comes_back() {
    let server = Server::new();
    let said = phux(&server, &["reopen", "--json"]);
    assert_eq!(said.code, Some(1), "{said:?}");
    let none = said.refusal();
    assert_eq!(none.1.as_deref(), Some("nothing_to_undo"));

    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let applied = client.done(&Request::open_tab(
        work,
        None,
        &OpenTab::of(command(&["cat"])),
    ));
    let at = format!("@{}", applied.blocks[0].alias.0);
    client.done(&Request::close(CloseTarget::Block(made(&applied)), 60_000));
    let back = phux(&server, &["reopen"]);
    assert_eq!(back.code, Some(0), "{back:?}");
    assert_eq!(back.out.trim(), at);
    phux(&server, &["snapshot", "--json", &at]).json();

    client.done(&Request::close(CloseTarget::Block(made(&applied)), 60_000));
    let told = phux(&server, &["reopen", "--json"]).json();
    assert_eq!(told["terminal_id"], at);
}

#[test]
fn a_hidden_block_is_listed_as_hidden() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let work = session(&mut client, "work");
    let tab = Request::open_tab(work, None, &OpenTab::of(command(&["cat"])));
    let applied = client.done(&tab);
    let shown = phux(&server, &["ls", "work"]).out;
    assert!(!shown.contains("hidden"), "{shown}");
    client.done(&Request::hide(made(&applied), work));
    let shown = phux(&server, &["ls", "work"]).out;
    assert!(shown.contains(", hidden"), "{shown}");
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[test]
fn a_worktree_gets_a_session() {
    let server = Server::new();
    let repo = server.home.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    fs::write(repo.join("f"), "hi\n").unwrap();
    git(&repo, &["add", "f"]);
    git(&repo, &["commit", "-m", "init"]);

    let plain = phux(&server, &["worktree", "new", "--repo", "repo", "feat"]);
    assert_eq!(plain.code, Some(0), "{plain:?}");
    assert!(plain.out.contains("Created session"), "{plain:?}");
    let listed = phux(&server, &["ls", "--json"]).json();
    let sessions = listed["sessions"].as_array().unwrap();
    assert!(
        sessions
            .iter()
            .any(|session| session["name"] == "repo-feat")
    );

    let path = server.home.path().join("other");
    let made = phux(
        &server,
        &[
            "worktree",
            "new",
            "--json",
            "--repo",
            "repo",
            "--path",
            path.to_str().unwrap(),
            "-s",
            "side",
            "side",
        ],
    )
    .json();
    assert_eq!(made["session"], "side");
    assert_eq!(made["branch"], "side");
    assert!(made["terminal_id"].is_number(), "{made}");

    let new = ["worktree", "new", "--json", "--repo", "repo"];
    let none = phux(&server, &[&new[..], &["none", "--", "/no/such"]].concat());
    assert_eq!(none.refusal().0, "spawn_failed");
    assert!(none.err.contains("phux worktree remove"), "{none:?}");
    let remove = ["worktree", "remove", "--repo", "repo", "none"];
    phux(&server, &remove).ok();

    let empty = server.home.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let refused = phux(
        &server,
        &[
            "worktree",
            "new",
            "--json",
            "--repo",
            empty.to_str().unwrap(),
            "nope",
        ],
    )
    .refusal();
    assert_eq!(refused.0, "workspace");
}

#[test]
fn a_worktree_is_opened_once_and_removed_with_its_session() {
    let server = Server::new();
    let repo = server.home.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init"]);
    git(&repo, &["commit", "--allow-empty", "-m", "init"]);
    git(&repo, &["worktree", "add", "-b", "feat", "../repo-feat"]);

    let run = |args: &[&str]| {
        let repo = ["--repo", "repo", "--json", "feat"];
        phux(&server, &[&["worktree"], args, &repo].concat())
    };
    let opened = run(&["open"]).json();
    assert_eq!(opened["session"], "repo-feat");
    assert_eq!(run(&["open"]).json(), opened);

    // It is known by where it was made and not by its name.
    let other = "renamed";
    phux(&server, &["rename", "repo-feat", other]);
    assert_eq!(run(&["open"]).json()["session"], other);
    let listed = phux(&server, &["worktree", "list", "--json", "repo"]).json();
    let feat = |listed: &serde_json::Value| {
        let all = listed["worktrees"].as_array().unwrap();
        all.iter().find(|one| one["branch"] == "feat").cloned()
    };
    let row = feat(&listed).unwrap();
    assert_eq!(
        (&row["session"], &row["bound"]),
        (&other.into(), &true.into())
    );

    let removed = run(&["remove"]).json();
    assert_eq!(removed["session"], other);
    assert_eq!(removed["killed_session"], true);
    let listed = phux(&server, &["ls", "--json"]).json();
    let sessions = listed["sessions"].as_array().unwrap();
    assert!(sessions.iter().all(|session| session["name"] != other));
    assert!(!server.home.path().join("repo-feat").exists());
}

#[test]
fn a_tab_without_a_name_is_renamed_by_what_ls_shows() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let plain = phux(&server, &["ls", "work"]).out;
    assert!(!plain.contains('^'), "{plain}");

    let shown = phux(&server, &["ls", "-l", "work"]).out;
    let row = shown.lines().find(|line| line.starts_with(&at));
    let keys: Vec<_> = row
        .expect(&shown)
        .split_whitespace()
        .filter(|cell| cell.starts_with('^'))
        .collect();
    let [block, tab] = keys[..] else {
        panic!("a block and its tab: {shown}");
    };
    assert_ne!(block, tab);
    assert_eq!(phux(&server, &["rename", tab, "logs"]).code, Some(0));
    assert_eq!(phux(&server, &["kill", "--yes", "work:logs"]).code, Some(0));

    let sessions = phux(&server, &["ls", "-l"]).out;
    assert!(sessions.contains("LIFETIME"), "{sessions}");
    assert!(sessions.contains("persistent"), "{sessions}");
}
