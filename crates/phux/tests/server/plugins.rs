//! What the server runs beside itself: the person's hooks, and what plugins
//! declare.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use phux_protocol::v2::client::Showing;
use serde_json::{Value, json};

use crate::cli::{claude, phux, with};
use crate::client::Client;
use crate::person::configure;
use crate::server::{Server, runs, until};

type Tested = Result<(), Box<dyn Error>>;

/// Hooks that write down what they were told, a line for each.
const EVENTS: [&str; 5] = [
    "after-new-pane",
    "pane-exit",
    "client-attached",
    "client-detached",
    "focus-changed",
];

fn hooks() -> String {
    let say = "echo $PHUX_EVENT,$PHUX_TERMINAL_ID,$PHUX_SESSION,$PHUX_EXIT_CODE >> $HOME/heard";
    let hook =
        |event| format!("[[hooks.{event}]]\naction = {{ kind = \"run\", command = \"{say}\" }}\n");
    EVENTS.iter().map(hook).collect()
}

fn hears(home: &Path, line: &str) {
    until(line, || {
        let heard = std::fs::read_to_string(home.join("heard")).ok()?;
        heard.lines().any(|had| had == line).then_some(())
    });
}

/// A session as requests name it.
fn key(server: &Server, name: &str) -> Result<phux_protocol::v2::SessionKey, Box<dyn Error>> {
    let listed = phux(server, &["ls", "--json", name]).json();
    let key = listed["sessions"][0]["key"].clone();
    Ok(serde_json::from_value(key)?)
}

/// It has the variables of the block that it is about, as a daemon from there
/// would, and never was in it.
#[test]
fn a_hook_is_no_daemon_from_a_block() -> Tested {
    let home = tempfile::tempdir()?;
    let phux_is = crate::server::built("phux");
    let phux_is = phux_is.display();
    let run = format!("{phux_is} relaunch @$PHUX_TERMINAL_ID >part 2>&1; mv part $HOME/again");
    let hook = format!("[[hooks.pane-exit]]\naction = {{ kind = \"run\", command = \"{run}\" }}\n");
    configure(home.path(), &hook)?;
    let server = Server::at(home);
    let made = phux(&server, &["spawn", "--retain", "--", "true"]);
    made.ok();
    let again = server.home.path().join("again");
    let again = until("the hook ran", || std::fs::read_to_string(&again).ok());
    assert!(again.contains("--approve-raw"), "{again}");
    Ok(())
}

/// Else it would act in the name of the person.
#[test]
fn a_hook_of_a_server_that_was_started_in_another_phux_is_still_known() -> Tested {
    let home = tempfile::tempdir()?;
    let phux_is = crate::server::built("phux");
    let run = format!(
        "{} mail read; echo $? >part; mv part $HOME/read",
        phux_is.display()
    );
    let hook = format!("[[hooks.pane-exit]]\naction = {{ kind = \"run\", command = \"{run}\" }}\n");
    configure(home.path(), &hook)?;
    let inside = home.path().join("inside");
    let script = format!(
        "#!/bin/sh\nexport PHUX_TERMINAL_ID=7 PHUX_TERMINAL_SERVER=/another/phux2.sock\nexec {} \"$@\"\n",
        phux_is.display()
    );
    std::fs::write(&inside, script)?;
    std::fs::set_permissions(&inside, std::fs::Permissions::from_mode(0o700))?;
    let server = Server::run_by(home, &inside);
    phux(&server, &["spawn", "--", "true"]).ok();
    let read = server.home.path().join("read");
    let read = until("the hook ran", || std::fs::read_to_string(&read).ok());
    assert_eq!(read, "2\n");
    Ok(())
}

/// What a server finds as it starts, and the pane that it opens first, are no
/// news. So each hook runs once for what happens while the server is there.
#[test]
fn a_hook_hears_nothing_of_how_a_server_begins_and_ends() -> Tested {
    let home = tempfile::tempdir()?;
    configure(home.path(), &hooks())?;
    let with_a_pane = home.path().join("with-a-pane");
    let phux_is = crate::server::built("phux");
    let script = format!(
        "#!/bin/sh\nexec {} \"$1\" \"$2\" server --session work\n",
        phux_is.display()
    );
    std::fs::write(&with_a_pane, script)?;
    std::fs::set_permissions(&with_a_pane, std::fs::Permissions::from_mode(0o700))?;
    let mut server = Server::run_by(home, &with_a_pane);
    let mut all = Vec::new();
    for _ in 0..2 {
        until("the first pane runs", || {
            let listed = phux(&server, &["ls", "--json", "work"]).json();
            (listed["blocks"][0]["run"]["state"] == "running").then_some(())
        });
        let short = with(&server, "work", &["sh", "-c", "read go; exit 3"]);
        phux(&server, &["send-keys", &short, "Enter"]).ok();
        let number = short.trim_start_matches('@');
        for line in [
            format!("after-new-pane,{number},work,"),
            format!("pane-exit,{number},,3"),
        ] {
            hears(server.home.path(), &line);
            all.push(line);
        }
        server.restart();
    }
    let heard = std::fs::read_to_string(server.home.path().join("heard"))?;
    let mut heard: Vec<_> = heard.lines().collect();
    heard.sort_unstable();
    all.sort_unstable();
    assert_eq!(heard, all);
    Ok(())
}

#[test]
fn a_hook_hears_what_it_did_on_1x() -> Tested {
    let home = tempfile::tempdir()?;
    configure(home.path(), &hooks())?;
    let server = Server::at(home);
    let home = server.home.path();

    let at = with(&server, "work", &["cat"]);
    let number = at.trim_start_matches('@');
    hears(home, &format!("after-new-pane,{number},work,"));

    let work = key(&server, "work")?;
    let mut client = Client::new(&server.socket());
    client.send(Showing {
        session: Some(work),
        tab: None,
        block: Some(serde_json::from_value(
            phux(&server, &["ls", "--json", "work"]).json()["blocks"][0]["id"].clone(),
        )?),
        zoomed: None,
        visible: None,
    });
    hears(home, "client-attached,,work,");
    hears(home, &format!("focus-changed,{number},,"));
    drop(client);
    hears(home, "client-detached,,work,");

    let ends = with(&server, "short", &["sh", "-c", "read go; exit 3"]);
    let go = phux(&server, &["send-keys", &ends, "Enter"]);
    assert_eq!(go.code, Some(0), "{go:?}");
    hears(
        home,
        &format!("pane-exit,{},,3", ends.trim_start_matches('@')),
    );
    let closed = phux(&server, &["kill", "--yes", &at]);
    assert_eq!(closed.code, Some(0), "{closed:?}");
    hears(home, &format!("pane-exit,{number},,"));

    // A command only connects. It shows nothing, so nobody attached.
    let heard = std::fs::read_to_string(home.join("heard"))?;
    let attached = heard
        .lines()
        .filter(|line| line.starts_with("client-attached"));
    assert_eq!(attached.count(), 1, "{heard}");
    Ok(())
}

/// What a file says, once it is all there.
fn line(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.strip_suffix('\n').map(str::to_owned)
}

/// A plugin with a script that goes on, and a command on an event.
fn plugin(home: &Path) -> Tested {
    let root = home.join("plugin");
    std::fs::create_dir(&root)?;
    std::fs::write(
        root.join("phux-plugin.toml"),
        r#"id = "test.beside"
name = "Beside"
version = "0.1.0"
min_phux_version = "0.0.2"

[[startup]]
id = "stays"
command = ["sh", "-c", 'echo $$ > "$PHUX_PLUGIN_STATE/pid"; echo "$PHUX_SOCKET" > "$HOME/socket"; echo "$PHUX_PLUGIN_STATE" > "$HOME/state"; echo "$PHUX_PLUGIN_STATE_ROOT" > "$HOME/keeps"; exec sleep 600']

[[events]]
id = "new"
title = "A new block"
on = "after-new-pane"
command = ["sh", "-c", 'echo "$PHUX_PLUGIN_STATE" > "$HOME/hook-keeps"; echo "$PHUX_PLUGIN_ID,$PHUX_TERMINAL_ID" >> "$HOME/heard"']
"#,
    )?;
    let manifest = root.join("phux-plugin.toml");
    configure(
        home,
        &format!("[[plugins]]\nmanifest = '{}'\n", manifest.display()),
    )?;
    Ok(())
}

#[test]
fn a_plugin_runs_beside_the_server_and_ends_with_it() -> Tested {
    let home = tempfile::tempdir()?;
    plugin(home.path())?;
    let mut server = Server::at(home);
    let home = server.home.path().to_path_buf();
    let state = PathBuf::from(until("its state", || line(&home.join("state"))));
    let pid = || line(&state.join("pid"))?.parse::<u32>().ok();
    let first = until("it runs", pid);
    let socket = until("a socket", || line(&home.join("socket")));
    assert_eq!(Path::new(&socket), server.socket());

    // The same directory for all that it runs, whatever runs it. Its data is
    // no part of the server, so the next kind of server finds it too.
    let root = home.join("plugin").display().to_string();
    let keeps = phux(&server, &["plugin", "state-path", &root]).out;
    with(&server, "hook", &["true"]);
    for from in ["keeps", "hook-keeps"] {
        let told = until(from, || line(&home.join(from)));
        assert_eq!(told, keeps.trim_end(), "{from}");
    }
    assert!(
        !state.starts_with(server.dir().canonicalize()?),
        "{state:?}"
    );

    let inspect = ["plugin", "inspect", "test.beside", "--json"];
    until("the server says that it runs", || {
        let said = phux(&server, &inspect).json();
        let of = &said["health"]["plugins"][0]["runtime"][0]["activation"];
        (of["value"] == "running").then_some(())
    });
    let log = phux(&server, &["plugin", "log", "--json"]).json();
    assert_eq!(
        Path::new(log["path"].as_str().ok_or("no path")?).parent(),
        state.ancestors().nth(3)
    );
    let ran = log["runs"].to_string();
    assert!(ran.contains("test.beside"), "{log}");

    server.restart();
    assert!(!runs(first), "it outlived its server");
    until("another", || pid().filter(|&pid| pid != first && runs(pid)));
    Ok(())
}

/// The server that takes over runs its own, and hears what happens then.
#[test]
fn a_new_server_starts_the_plugin_again() -> Tested {
    let home = tempfile::tempdir()?;
    plugin(home.path())?;
    let server = Server::at(home);
    let home = server.home.path().to_path_buf();
    let state = PathBuf::from(until("its state", || line(&home.join("state"))));
    let pid = || line(&state.join("pid"))?.parse::<u32>().ok();
    let first = until("it runs", pid);
    let at = with(&server, "work", &["cat"]);
    hears(
        &home,
        &format!("test.beside,{}", at.trim_start_matches('@')),
    );

    let said = phux(&server, &["upgrade", "--json"]);
    assert_eq!(said.code, Some(0), "{said:?}");
    until("another", || pid().filter(|&pid| pid != first && runs(pid)));
    assert!(!runs(first), "two of it would run");

    let next = with(&server, "next", &["cat"]);
    hears(
        &home,
        &format!("test.beside,{}", next.trim_start_matches('@')),
    );
    let heard = std::fs::read_to_string(home.join("heard"))?;
    assert_eq!(
        heard.lines().count(),
        2,
        "what was there is not new: {heard}"
    );
    Ok(())
}

#[test]
fn a_plugin_that_is_turned_off_ends_at_once() -> Tested {
    let home = tempfile::tempdir()?;
    plugin(home.path())?;
    let server = Server::at(home);
    let home = server.home.path();
    let state = PathBuf::from(until("its state", || line(&home.join("state"))));
    let pid = until("it runs", || line(&state.join("pid"))?.parse::<u32>().ok());

    configure(home, "")?;
    let said = phux(&server, &["config", "reload"]);
    assert_eq!(said.code, Some(0), "{said:?}");
    until("its end", || (!runs(pid)).then_some(()));
    Ok(())
}

/// The example plugin, as it is: it hears each session that comes, bells, and
/// what a new server says, and nothing of what was there before it.
#[test]
fn an_event_script_goes_on_with_the_server_that_takes_over() -> Tested {
    let home = tempfile::tempdir()?;
    let example =
        Path::new(&std::env::var("CARGO_MANIFEST_DIR")?).join("../../examples/plugins/lua-journal");
    let manifest = example.join("phux-plugin.toml");
    let of = format!("[[plugins]]\nmanifest = '{}'\n", manifest.display());
    configure(home.path(), &of)?;
    let server = Server::at(home);
    let log = || phux(&server, &["plugin", "log", "--startup=journal"]).out;
    let says = |line: &str, times: usize| {
        until(line, || {
            let log = log();
            let had = log.lines().filter(|had| had.ends_with(line)).count();
            (had == times).then_some(())
        });
    };
    says("listening", 1);
    with(&server, "first", &["cat"]);
    says("session created first", 1);

    let said = phux(&server, &["upgrade", "--json"]);
    assert_eq!(said.code, Some(0), "{said:?}");
    says("listening", 2);
    let rings = with(&server, "second", &["sh", "-c", "printf '\\007'; exec cat"]);
    says("session created second", 1);
    let block = rings.trim_start_matches('@');
    says(&format!("bell in block:{block}"), 1);
    assert_eq!(log().matches("session created first").count(), 1);
    Ok(())
}

/// A script may do what its manifest grants, and here that is nothing: what a
/// creator's method reaches, phux cannot tell.
#[test]
fn an_event_script_without_a_grant_calls_no_creator() -> Tested {
    let home = tempfile::tempdir()?;
    let root = home.path().join("plugin");
    std::fs::create_dir(&root)?;
    let manifest = root.join("phux-plugin.toml");
    let text = r#"
id = "test.asks"
name = "Asks"
version = "0.1.0"
min_phux_version = "0.0.2"

[[lua.scripts]]
name = "asks"
path = "asks.lua"
"#;
    std::fs::write(&manifest, text)?;
    let script = r#"
rex.on("phux.data_changed", function(_, event) print("heard", event.key) end)
local _, why = rex.call("block.call", { block_id = "block:1", method = "end" })
print(why, #rex.call("session.list").sessions)
local kept = rex.call("phux.data.set", { key = "test.asks/own", value = "mine" })
local _, other = rex.call("phux.data.get", { key = "test.else/own" })
local _, all = rex.call("phux.data.list", {})
local _, trick = rex.call("phux.data.list", { key = "test.asks/x", prefix = "" })
local _, both = rex.call("phux.data.get", { key = "test.else/own", prefix = "test.asks/" })
print(kept and "kept", other, all, trick, both)
"#;
    std::fs::write(root.join("asks.lua"), script)?;
    let of = format!("[[plugins]]\nmanifest = '{}'\n", manifest.display());
    configure(home.path(), &of)?;
    let server = Server::at(home);
    until("its refusal", || {
        let said = phux(&server, &["plugin", "log", "--startup=asks"]).out;
        let refused = said.matches("permission_denied").count();
        (refused == 4 && said.contains("kept\t") && said.contains("capability denied"))
            .then_some(())
    });

    // It does not even hear what others call theirs. It listens once its body
    // is over, so each is said until it hears.
    let mut n = 0;
    let log = until("its own", || {
        n += 1;
        for key in ["test.else/new", "test.asks/new"] {
            let set =
                format!("assert(rex.call('phux.data.set', {{ key = '{key}', value = {n} }}))");
            phux(&server, &["lua", "do", "-e", &set]).ok();
        }
        let said = phux(&server, &["plugin", "log", "--startup=asks"]).out;
        said.contains("heard\ttest.asks/new").then_some(said)
    });
    assert!(!log.contains("test.else/new"), "{log}");
    Ok(())
}

/// Where a script finds what the bundled plugins publish.
#[test]
fn what_usage_and_agent_stats_publish_is_a_value_of_the_server() {
    let server = Server::new();
    let kept = |key: &str| {
        let read = format!("return assert(rex.call('phux.data.get', {{ key = '{key}' }}))");
        let row = phux(&server, &["lua", "do", "--json", "-e", &read]).json();
        serde_json::from_str::<Value>(row["value"].as_str().unwrap_or_default()).ok()
    };
    let usage = phux(&server, &["agent", "usage", "--publish", "--json"]).json();
    assert_eq!(kept("com.phux.usage/v1"), Some(usage));
    let stats = phux(&server, &["agent-stats-worker", "--publish"]);
    assert_eq!(stats.code, Some(0), "{stats:?}");
    let stats = kept("com.phux.agent-stats/v1");
    assert_eq!(stats, Some(json!({ "v": 1, "agents": {} })));
}

/// Its sampler starts with the server, and goes on from what it saved.
#[test]
fn host_stats_are_a_value_of_the_server_and_outlive_it() -> Tested {
    let home = tempfile::tempdir()?;
    // A development build does not unpack the bundled ones.
    let plugin = std::env::var("CARGO_MANIFEST_DIR")? + "/../../plugins/host-stats";
    let of = format!("[[plugins]]\nmanifest = '{plugin}/phux-plugin.toml'\n");
    configure(home.path(), &of)?;
    std::fs::create_dir_all(home.path().join(".local/bin"))?;
    let phux_is = crate::server::built("phux");
    std::os::unix::fs::symlink(phux_is, home.path().join(".local/bin/phux"))?;
    let mut server = Server::at(home);
    let kept = |server: &Server, least: usize| {
        until("a sample", || {
            let read = "return rex.call('phux.data.get', { key = 'com.phux.host-stats/v1' })";
            let row = phux(server, &["lua", "do", "--json", "-e", read]);
            let row: Value = serde_json::from_str(&row.out).ok()?;
            let stats: Value = serde_json::from_str(row["value"].as_str()?).ok()?;
            let shown = phux(server, &["host-stats-worker"]).out;
            let samples = shown
                .lines()
                .find_map(|line| line.strip_prefix("history"))?;
            let samples: usize = samples.split_whitespace().next()?.parse().ok()?;
            // What is shown has one of its own.
            (samples > least).then_some(stats)
        })
    };
    let first = kept(&server, 1);
    assert_eq!(first["v"], 1, "{first}");
    let load = first["latest"]["load"].as_array().map(Vec::len);
    assert_eq!(load, Some(3), "{first}");
    assert_eq!(first["latest"]["agents"], 0, "{first}");

    let at = with(&server, "work", &["cat"]);
    phux(
        &server,
        &["agent", "set", "--name", "fox", "--kind", "claude", &at],
    )
    .ok();
    until("the agent", || {
        let fresh = phux(&server, &["host-stats-worker", "--json"]).out;
        let fresh: Value = serde_json::from_str(&fresh).ok()?;
        (fresh["latest"]["agents"] == 1).then_some(())
    });

    server.restart();
    kept(&server, 2);
    Ok(())
}

/// Doctor says it when a plugin does not load, and when its package is no
/// longer the one that was installed.
#[test]
fn doctor_names_a_plugin_that_is_broken() -> Tested {
    let home = tempfile::tempdir()?;
    let source = home.path().join("source");
    std::fs::create_dir(&source)?;
    let manifest = "id = 'test.sound'\nname = 'Sound'\nversion = '0.1.0'\n\
                    min_phux_version = '0.0.2'\n";
    std::fs::write(source.join("phux-plugin.toml"), manifest)?;
    std::fs::write(source.join("payload"), "as it came")?;
    let server = Server::at(home);
    let says = || {
        // It fails when a check does.
        let doctor = phux(&server, &["doctor", "--json"]);
        let doctor: Value = serde_json::from_str(&doctor.out).unwrap_or_default();
        let checks = doctor["checks"].as_array().cloned().unwrap_or_default();
        let check = checks.into_iter().find(|check| check["name"] == "plugins");
        check.map(|check| (check["status"].clone(), check["detail"].to_string()))
    };
    let path = source.display().to_string();
    phux(&server, &["plugin", "install", &path, "--yes"]).ok();
    assert_eq!(says(), Some((json!("pass"), "\"2 plugins\"".to_owned())));

    let listed = phux(&server, &["plugin", "list", "--json"]).json();
    let installed = listed["plugins"][0]["plugin_root"].as_str();
    let installed = PathBuf::from(installed.ok_or("no plugin_root")?);
    std::fs::write(installed.join("payload"), "changed since")?;
    let (status, detail) = says().ok_or("no check")?;
    assert_eq!(status, "fail", "{detail}");
    assert!(detail.contains("package"), "{detail}");

    std::fs::write(installed.join("payload"), "as it came")?;
    std::fs::write(source.join("phux-plugin.toml"), "id = 7")?;
    let linked = format!("[[plugins]]\nmanifest = '{path}/phux-plugin.toml'\n");
    configure(server.home.path(), &linked)?;
    let (status, detail) = says().ok_or("no check")?;
    assert_eq!(status, "fail", "{detail}");
    assert!(detail.contains("source/phux-plugin.toml"), "{detail}");
    Ok(())
}

/// What a plugin declares of an agent counts until one runs and says itself
/// what it does.
#[test]
fn an_agent_that_runs_goes_over_what_its_plugin_declares() -> Tested {
    let home = tempfile::tempdir()?;
    let manifest = home.path().join("phux-plugin.toml");
    let declared = "id = 'test.agents'\nname = 'Agents'\nversion = '0.1.0'\n\
                    min_phux_version = '0.0.2'\n\
                    [[agents]]\nid = 'claude'\nlabel = 'Claude'\nstate = 'idle'\n";
    std::fs::write(&manifest, declared)?;
    let of = format!("[[plugins]]\nmanifest = '{}'\n", manifest.display());
    configure(home.path(), &of)?;
    let server = Server::at(home);
    let says = || phux(&server, &["config", "agents", "--json"]).json()["agents"][0].clone();
    let before = says();
    assert_eq!(before["source"], "manifest", "{before}");

    let at = with(&server, "work", &[&claude(&server), "-c", "cat; :"]);
    phux(&server, &["ask", "--json", &at, "Go?"]).json();
    phux(&server, &["agent", "report-state", &at, "working"]).ok();
    let live = until("it works", || {
        Some(says()).filter(|agent| agent["state"] == "working")
    });
    assert_eq!(live["source"], "runtime", "{live}");
    assert_eq!(live["runtime"]["asked"], true, "{live}");
    assert_eq!(live["runtime"]["terminal"], at.as_str(), "{live}");
    Ok(())
}
