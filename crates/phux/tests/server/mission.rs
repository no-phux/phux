//! `phux mission`: who does what for one goal, and what is proved.

use std::fs;
use std::path::Path;
use std::process::Command;

use phux_protocol::v2::{DataAt, SessionKey};
use serde_json::{Value, json};

use crate::agent_start::plugin;
use crate::cli::{phux, phux_command, shows, with};
use crate::client::Client;
use crate::creators::{announce, block_id, list_done, register};
use crate::data::write_at;
use crate::door::Door;
use crate::person::configure;
use crate::server::{Server, built, until};

/// Missions are a plugin, and off until the config says so. The phux in Rust has
/// them in itself, and passes over this.
pub fn turn_on(home: &Path) {
    let config = home.join(".config/phux/config.toml");
    let was = fs::read_to_string(config).unwrap_or_default();
    configure(home, &(was + "\n[builtin-plugins]\nmission = true\n")).unwrap();
}

pub fn with_missions() -> Server {
    let home = tempfile::tempdir().unwrap();
    turn_on(home.path());
    Server::at(home)
}

/// A session `work` with a goal.
fn mission(server: &Server) -> String {
    let at = with(server, "work", &["cat"]);
    phux(server, &["mission", "new", "Ship it", "-s", "work"]).ok();
    at
}

fn add(server: &Server, title: &str) -> Value {
    phux(server, &["mission", "add", title, "--json"]).json()["task"]["task"].clone()
}

/// Its tasks.
fn board(server: &Server) -> Vec<Value> {
    let shown = phux(server, &["mission", "--json"]).json();
    assert_eq!(shown["missions"][0]["goal"], "Ship it");
    shown["missions"][0]["tasks"].as_array().unwrap().clone()
}

fn is(server: &Server, task: usize, state: &str) {
    until(state, || {
        (board(server)[task - 1]["state"] == state).then_some(())
    });
}

#[test]
fn a_task_is_done_only_when_its_check_passes() {
    let server = with_missions();
    let none = phux(&server, &["mission", "--json"]).refusal();
    assert_eq!(none.0, "mission_not_found");
    mission(&server);
    let brief = "one\n$(touch ran)";
    let added = phux(&server, &["mission", "add", "a", "-m", brief]);
    assert_eq!(added.out.trim(), "1", "{added:?}");
    assert_eq!(board(&server)[0]["state"], "open");

    let say = ["mission", "say", "half of it", "-t", "1"];
    phux(&server, &say).ok();
    let done = |check: &[&str]| {
        let args = ["mission", "done", "-t", "1", "--json", "--"];
        phux(&server, &[&args, check].concat())
    };
    let failed = done(&["sh", "-c", "exit 3"]);
    assert_eq!(failed.refusal().0, "mission_check_failed");
    let missing = done(&["there-is-no-such-program"]);
    assert_eq!(missing.refusal().0, "mission_check_failed");
    let task = &board(&server)[0];
    assert_eq!(task["state"], "open");
    assert_eq!(task["said"].as_array().unwrap().len(), 3, "{task}");

    // What it prints is not the answer.
    let passed = done(&["echo", "fine"]).json();
    assert_eq!(passed["task"]["state"], "done");
    let proof = &passed["task"]["done"]["proof"];
    assert_eq!(proof["command"], json!(["echo", "fine"]));
    assert_eq!(done(&["true"]).refusal().0, "mission_not_startable");

    let shown = phux(&server, &["mission", "show", "1"]).out;
    assert!(shown.contains("$(touch ran)"), "{shown}");
    assert!(!server.home.path().join("ran").exists());
    let shown = phux(&server, &["mission"]).out;
    assert!(shown.starts_with("Ship it (work, 1 of 1 done)"), "{shown}");
    assert!(shown.contains("echo fine: ok"), "{shown}");

    // A number is a task, not a program.
    let no = phux(&server, &["mission", "done", "1", "--json", "--", "true"]).refusal();
    assert_eq!(no.0, "usage_error");
    let coloured = phux(&server, &["mission", "--color", "always"]).out;
    assert!(
        coloured.starts_with("\u{1b}[1mShip it\u{1b}[0m (work"),
        "{coloured}"
    );
    // What is done is not taken off the list by a wrong number.
    let no = phux(&server, &["mission", "drop", "1", "--json"]).refusal();
    assert_eq!(no.0, "mission_not_startable");
    phux(&server, &["mission", "reopen", "1"]).ok();
    assert_eq!(board(&server)[0]["state"], "open");
    phux(&server, &["mission", "drop", "1"]).ok();
    assert_eq!(board(&server)[0]["state"], "dropped");
    let shown = phux(&server, &["mission"]).out;
    assert!(shown.contains("dropped: 1 a"), "{shown}");
}

/// The commit and whether the files were those of it.
#[test]
fn a_proof_names_the_commit() {
    let server = with_missions();
    mission(&server);
    let repo = server.home.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let mut git = Command::new("git");
        let git = git.args(["-c", "user.name=a", "-c", "user.email=a@a.invalid"]);
        let git = git.env("HOME", server.home.path()).current_dir(&repo);
        assert!(git.args(args).output().unwrap().status.success());
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "a"]);
    let done = |check: &str| {
        let number = add(&server, "a").to_string();
        let mut done = phux_command(server.home.path(), &server.socket());
        let args = ["mission", "done", "--json", "-t", &number, "--", "sh", "-c"];
        let out = done.args(args).arg(check).current_dir(&repo).output();
        let said: Value = serde_json::from_slice(&out.unwrap().stdout).unwrap();
        said["task"]["done"]["proof"].clone()
    };
    let clean = done("true");
    assert_eq!(clean["clean"], true, "{clean}");
    assert_eq!(clean["commit"].as_str().unwrap().len(), 40);
    assert_eq!(done("touch new")["clean"], false);
}

/// Where only one can be meant, nobody has to name it.
#[test]
fn the_only_one_is_meant() {
    let server = with_missions();
    let new = ["mission", "new", "Ship it", "--json"];
    assert_eq!(phux(&server, &new).refusal().0, "ambiguous_target");
    with(&server, "work", &["cat"]);
    assert_eq!(phux(&server, &new).json()["missions"][0]["session"], "work");
    // A mission that runs there is replaced only by who names its session.
    phux(&server, &new).ok();
    let another = ["mission", "new", "Another", "--json"];
    assert_eq!(phux(&server, &another).refusal().0, "ambiguous_target");
    add(&server, "a");
    for one in [&new, &another] {
        let kept = phux(&server, one);
        assert_eq!(kept.refusal().0, "ambiguous_target");
        assert!(kept.err.contains("'Ship it'"), "{kept:?}");
        assert!(kept.err.contains("-s work"), "{kept:?}");
    }
    assert_eq!(board(&server).len(), 1);
    phux(&server, &["mission", "new", "Another", "-s", "work"]).ok();
    let shown = phux(&server, &["mission", "--json"]).json();
    assert_eq!(shown["missions"][0]["goal"], "Another");
    assert_eq!(shown["missions"][0]["tasks"][0]["title"], "a");

    with(&server, "other", &["cat"]);
    let several = phux(&server, &new);
    assert_eq!(several.refusal().0, "ambiguous_target");
    assert!(several.err.contains("'work'"), "{several:?}");

    // Outside of every block no task is this one's.
    let none = phux(&server, &["mission", "show", "--json"]);
    assert_eq!(none.refusal().0, "ambiguous_target");
    // No integration is there, and then one.
    let start = ["mission", "start", "1", "--json"];
    assert_eq!(phux(&server, &start).refusal().0, "usage_error");
    plugin(&server);
    // What follows `--` is for the agent, and never the integration's name.
    let template = server.home.path().join("plugin/integrations/fake.toml");
    let echoes = fs::read_to_string(&template).unwrap();
    let echoes = echoes.replace("echo it-runs", "echo \\\"$0 $1\\\"");
    fs::write(&template, echoes).unwrap();
    let start = [&start[..], &["--", "--model", "x"]].concat();
    let started = phux(&server, &start).json();
    let at = started["task"]["block"]["at"].as_str().unwrap();
    shows(&server, at, "--model x");
}

#[test]
fn many_add_at_once_and_none_is_lost() {
    let server = with_missions();
    mission(&server);
    let mut numbers = std::thread::scope(|scope| {
        let adds = [(); 20].map(|()| scope.spawn(|| add(&server, "a").as_u64().unwrap()));
        adds.map(|one| one.join().unwrap())
    });
    numbers.sort_unstable();
    assert_eq!(numbers, std::array::from_fn(|at| at as u64 + 1));
    assert_eq!(board(&server).len(), 20);
}

/// It is told where to read, and no shell sees the brief.
#[test]
fn an_agent_is_started_on_a_task_and_outlives_the_server() {
    let mut server = with_missions();
    plugin(&server);
    let template = server.home.path().join("plugin/integrations/fake.toml");
    let was = fs::read_to_string(&template).unwrap();
    let echoes = was.replace("echo it-runs", "echo \\\"$0\\\"");
    assert_ne!(was, echoes);
    fs::write(&template, echoes).unwrap();
    mission(&server);
    phux(&server, &["mission", "add", "a", "-m", "$(touch ran)"]).ok();

    let started = phux(&server, &["mission", "start", "1", "fake", "--json"]).json();
    let at = started["task"]["block"]["at"].as_str().unwrap().to_owned();
    shows(&server, &at, "phux mission show 1 -s work");
    let again = phux(&server, &["mission", "start", "1", "fake", "--json"]);
    assert_eq!(again.refusal().0, "mission_already_started");
    assert!(!server.home.path().join("ran").exists());

    server.crash();
    let task = until("the task", || board(&server).pop());
    assert_eq!(task["title"], "a");
    phux(&server, &["kill", &at, "--yes"]).ok();
    until("nobody does it", || {
        let state = board(&server)[0]["state"].clone();
        (state == "open" || state == "stopped").then_some(())
    });
    phux(&server, &["mission", "start", "1", "fake"]).ok();
}

/// Typed in a block, it means the task of that block.
#[test]
fn a_block_speaks_of_its_own_task() {
    let server = with_missions();
    mission(&server);
    add(&server, "a");
    add(&server, "b");
    let phux = built("phux").into_string().unwrap();
    let says =
        format!("{phux} mission take 2 && {phux} mission say here && {phux} mission show; cat");
    let at = with(&server, "other", &["sh", "-c", &says]);
    // What it says last stands on the screen, or why it could not.
    shows(&server, &at, "2  b");
    let task = &board(&server)[1];
    assert_eq!(task["said"][0]["text"], "here", "{task}");
    assert_eq!(task["said"][0]["by"], at.as_str(), "{task}");
    assert_eq!(task["block"]["at"], at.as_str(), "{task}");
}

/// A terminal is only one kind of block.
#[test]
fn a_block_of_any_creator_does_a_task() {
    let server = with_missions();
    mission(&server);
    add(&server, "a");
    let mut door = Door::open(&server.socket());
    door.send_line(&register("acme.rooms", None));
    let ready = door.until_type("creator_ready");
    door.send_line(&announce(&ready, "r-1", "Room", "work"));
    let announced = door.until_type("block_announced");
    door.send_line(&list_done(&ready));
    let block = block_id(&announced);

    let take = ["mission", "take", "1", "--block", &format!("^{block}")];
    phux(&server, &take).ok();
    is(&server, 1, "running");
    let known = &announced["answer"]["ok"]["new"];
    let status = json!({
        "type": "block_status", "block": block, "generation": ready["generation"],
        "run": known["run"], "activity": "idle",
    });
    door.send_line(&status.to_string());
    is(&server, 1, "idle");
}

/// The tasks go with their session, so it is said before.
#[test]
fn a_kill_names_the_open_tasks() {
    let server = with_missions();
    mission(&server);
    add(&server, "the login page");
    let asked = phux(&server, &["kill", "work"]);
    assert_ne!(asked.code, Some(0));
    assert!(asked.err.contains("the login page"), "{asked:?}");
}

/// What a later phux wrote otherwise hides no other task, and keeps no session.
#[test]
fn a_task_that_cannot_be_read_stops_nothing() {
    let server = with_missions();
    mission(&server);
    add(&server, "the login page");
    with(&server, "other", &["cat"]);
    phux(&server, &["mission", "new", "Else", "-s", "other"]).ok();
    let sessions = phux(&server, &["ls", "--json"]).json()["sessions"].clone();
    let mut sessions = sessions.as_array().unwrap().iter();
    let work = sessions.find(|one| one["name"] == "work").unwrap();
    let work: SessionKey = serde_json::from_value(work["key"].clone()).unwrap();
    let mut client = Client::new(&server.socket());
    write_at(
        &mut client,
        DataAt::Session(work),
        "mission/2",
        Some(b"7"),
        None,
    );

    let shown = phux(&server, &["mission", "--json"]).json();
    let missions = shown["missions"].as_array().unwrap();
    assert_eq!(missions.len(), 2, "{shown}");
    let work = missions
        .iter()
        .find(|one| one["session"] == "work")
        .unwrap();
    assert_eq!(work["unread"], json!([2]));
    assert_eq!(work["tasks"][0]["title"], "the login page");
    let next = phux(&server, &["mission", "add", "b", "-s", "work", "--json"]).json();
    assert_eq!(next["task"]["task"], 3);
    phux(&server, &["kill", "work", "--yes"]).ok();
}

/// What phux 1.x kept comes once, and its file stays as it is.
#[test]
fn old_tasks_are_brought_once_and_kept() {
    let server = with_missions();
    mission(&server);
    let import = ["mission", "import", "--json"];
    assert_eq!(phux(&server, &import).code, Some(0), "there is no store");
    let store = old_store(
        &server,
        "INSERT INTO objective VALUES
             (x'01', 'a', 1, 'a/1', 'one', 'its brief', 'needs_you', 1, '1', '2', 0),
             (x'02', 'a', 2, 'a/2', 'two', '', 'done', 1, '2', '2', 0),
             (x'03', 'b', 1, 'b/1', 'three', '', 'todo', 1, '3', '3', 1);",
    );
    let was = fs::read(&store).unwrap();

    phux(&server, &["mission", "import", "a"]).ok();
    assert_eq!(board(&server).len(), 2);
    phux(&server, &import).ok();
    phux(&server, &import).ok();
    let tasks = board(&server);
    let states: Vec<_> = tasks.iter().map(|task| &task["state"]).collect();
    assert_eq!(states, ["open", "done", "dropped"]);
    assert_eq!(tasks[0]["brief"], "its brief");
    assert_eq!(fs::read(&store).unwrap(), was);
}

/// A store of phux 1.x where this server's `import` looks.
fn old_store(server: &Server, tasks: &str) -> std::path::PathBuf {
    let dir = server.home.path().join(".local/state/phux-dev/work");
    fs::create_dir_all(&dir).unwrap();
    let store = dir.join("work-v1.sqlite");
    let old = rusqlite::Connection::open(&store).unwrap();
    old.execute_batch(
        "CREATE TABLE objective (id BLOB, repo TEXT, alias_number INTEGER, display_alias TEXT,
             title TEXT, description TEXT, state TEXT, revision INTEGER, created_at TEXT,
             updated_at TEXT, archived INTEGER);",
    )
    .unwrap();
    old.execute_batch(tasks).unwrap();
    store
}

/// Two that import at the same moment, and one that was cut off before.
#[test]
fn no_old_task_comes_twice() {
    let server = with_missions();
    mission(&server);
    old_store(
        &server,
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60)
         INSERT INTO objective SELECT x'01', 'a', i, 'a/' || i, 'task ' || i, '',
             iif(i % 2, 'done', 'todo'), 1, printf('%03d', i), '2', 0 FROM n;",
    );
    let import = || {
        let mut command = phux_command(server.home.path(), &server.socket());
        command.args(["mission", "import"]).spawn().unwrap()
    };
    let mut cut = import();
    until("some came", || (!board(&server).is_empty()).then_some(()));
    cut.kill().unwrap();
    cut.wait().unwrap();
    for mut one in [import(), import()] {
        assert!(one.wait().unwrap().success());
    }
    let tasks = board(&server);
    let titles: std::collections::BTreeSet<_> =
        tasks.iter().map(|task| task["title"].to_string()).collect();
    assert_eq!((tasks.len(), titles.len()), (60, 60));
    assert_eq!(tasks[0]["state"], "open", "what is left to do comes first");
}
