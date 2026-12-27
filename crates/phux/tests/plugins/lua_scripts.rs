//! `[[lua.scripts]]`: the example plugin's event script runs under the
//! server's sidecar supervision, hears events, survives its process being
//! killed, and shows in `phux plugin inspect`.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::support::{PrivateServer, TestHome, repo_root};

const ID: &str = "com.phux.example.lua-journal";

#[test]
fn local_scripts_work_offline_but_event_subscriptions_need_a_server() {
    let home = TestHome::new();
    let run = |script| {
        home.run(&[
            "--socket",
            "absent.sock",
            "lua",
            "do",
            "-e",
            script,
            "--for",
            "1",
        ])
    };
    let (code, out, err) = run("return 6 * 7");
    assert_eq!((code, out.trim()), (0, "42"), "{err}");
    let (code, out, err) = run("rex.on('pane.created', function() end)");
    assert_eq!(code, 1, "{out} {err}");
    assert!(err.contains("phux server"), "{err}");
}

#[test]
fn script_and_action_share_the_target_and_one_stdin_object() {
    let home = TestHome::new();
    let input = home.scratch.join("args.json");
    std::fs::write(&input, r#"{"n":42}"#).unwrap();
    let script = r#"
        local n = rex.args.n
        rex.action{ name = "show", title = "Show", args = { n = "number", id = "string" },
            run = function(ctx, args)
                assert(ctx.block_id == "block:17" and ctx.block_id == rex.block_id)
                assert(ctx.session_id == "session:work")
                return n + args.n .. ":" .. type(args.id)
            end }
    "#;
    let (code, out, err) = home.run_with(
        &[
            "lua", "do", "-s", "work", "-b", "@17", "-e", script, "--action", "show", "--args",
            "-", "id=7",
        ],
        |cmd| {
            cmd.stdin(std::fs::File::open(input).unwrap());
        },
    );
    assert_eq!((code, out.trim()), (0, "84:string"), "{err}");
    let (code, _, err) = home.run(&["lua", "do", "-", "--args", "-"]);
    assert_eq!(code, 1);
    assert!(err.contains("--args @FILE"), "{err}");
}

#[test]
fn broken_config_never_runs_an_unselected_init_file() {
    let home = TestHome::new();
    let path = home.config_toml();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "[lua]\ninit = [bad").unwrap();
    std::fs::write(path.with_file_name("init.lua"), "error('wrong init', 0)").unwrap();
    for args in [&["lua", "check"][..], &["lua", "do", "hi"]] {
        let (code, out, err) = home.run(args);
        assert_ne!(code, 0);
        assert!(err.contains("config.toml"), "{out}{err}");
        assert!(!format!("{out}{err}").contains("wrong init"));
    }
}

#[test]
fn json_reserves_stdout_for_the_result_even_when_lua_prints() {
    let home = TestHome::new();
    let noisy = "print('trace'); io.write('noise'); io.stdout:write('more')";
    std::fs::write(home.scratch.join("init.lua"), noisy).unwrap();
    for verb in ["check", "actions", "keymap"] {
        let out = home.run_ok(&["lua", verb, "--config", "init.lua", "--json"]);
        serde_json::from_str::<serde_json::Value>(&out).unwrap();
    }
    let run = |tail| home.run(&["lua", "do", "--json", "-e", &format!("{noisy}; {tail}")]);
    let (code, out, err) = run("return 42");
    assert_eq!((code, out.trim()), (0, "42"), "{err}");
    let (code, out, err) = run("error('failed', 0)");
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    serde_json::from_str::<serde_json::Value>(&err).unwrap();
}

#[test]
fn action_list_locates_definitions_and_keeps_the_json_contract() {
    let home = TestHome::new();
    let action = "rex.action{name='go',title='Go',keywords='find',repeats=true,run=function() end}";
    std::fs::write(home.scratch.join("init.lua"), action).unwrap();
    let mut cmd = home.command(&["lua", "actions", "--config", "init.lua"]);
    let text = crate::common::Out::of(&mut cmd).ok();
    assert!(
        text.contains("SOURCE") && text.contains("init.lua:1"),
        "{text}"
    );
    let rows = crate::common::Out::of(cmd.arg("--json")).json();
    assert_eq!(
        rows,
        serde_json::json!([{
            "name":"go", "title":"Go", "description":null, "category":"Actions",
            "args":null, "source":"init.lua:1"
        }])
    );
    let (code, out, err) = home.run(&["lua", "do", "go", "--config", "init.lua", "-a", "other"]);
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(err.contains("--action requires a script"), "{err}");
}

#[test]
fn failed_config_does_not_publish_partial_lists() {
    let home = TestHome::new();
    std::fs::write(
        home.scratch.join("init.lua"),
        "rex.bind('cmd+d', 'pane.split')\nrex.host(false)\n\
         rex.unbind('ctrl+b>c')\nrex.set('prefix', 'ctrl+g')\nerror('broken config', 0)",
    )
    .unwrap();
    for verb in ["actions", "keymap"] {
        let mut cmd = home.command(&["lua", verb, "--config", "init.lua", "--json"]);
        let result = crate::common::Out::of(&mut cmd);
        assert_eq!(result.code, 1, "{verb}: {result:?}");
        let doc = result.json_error();
        let err = doc["error"]["message"].as_str().unwrap();
        assert!(err.contains("broken config"), "{err}");
        assert!(err.contains("init.lua:2: rex.host"), "{err}");
        assert!(!err.contains("error init.lua"), "{err}");
    }
    let (code, out, err) = home.run(&["lua", "check", "--config", "init.lua"]);
    assert_eq!(code, 1);
    assert_eq!(format!("{out}{err}").matches("broken config").count(), 1);
    assert!(
        out.contains("Removals: 1") && out.contains("Settings: 1"),
        "{out}"
    );
    assert!(out.contains("Loading stopped"), "{out}");
    let (code, out, _) = home.run(&["lua", "check", "--config", "init.lua", "--json"]);
    assert_eq!(code, 1);
    let check: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(check["ok"], false);
    assert_eq!(check["error"], "broken config");
    assert_eq!(check["removals"], 1);
    assert_eq!(check["settings"]["prefix"], "ctrl+g");
    let diagnostics = check["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["source"], "init.lua:2");
    let message = diagnostics[0]["message"].as_str().unwrap();
    assert!(message.contains("rex.host"), "{message}");
}

#[test]
fn lua_config_errors_locate_each_file_once() {
    let home = TestHome::new();
    let init = home.scratch.join("init.lua");
    std::fs::create_dir(home.scratch.join("sub")).unwrap();
    std::fs::write(home.scratch.join("sub/init.lua"), "rex.host(false)").unwrap();
    std::fs::write(home.scratch.join("more.lua"), "rex.mode('Bad')").unwrap();
    let message = "oops: 42: other.lua:7: stop";
    let script = format!("require('more'); require('sub')\nerror('{message}')");
    let spaced = home.scratch.join("dev: init.lua");
    std::fs::write(&init, &script).unwrap();
    std::fs::write(&spaced, &script).unwrap();
    for config in [
        "init.lua",
        init.to_str().unwrap(),
        "dev: init.lua",
        spaced.to_str().unwrap(),
    ] {
        let expected = format!("{config}:2: {message}");
        for verb in ["actions", "keymap"] {
            let (code, out, err) = home.run(&["lua", verb, "--config", config]);
            assert_eq!((code, out.as_str()), (1, ""));
            assert!(err.contains("more.lua:1: invalid key mode"), "{err}");
            assert!(err.contains("sub/init.lua:1: rex.host"), "{err}");
            assert!(err.contains(&expected), "{err}");
            assert_eq!(err.matches("init.lua").count(), 2, "{err}");
        }
        let (code, out, err) = home.run(&["lua", "do", "go", "--config", config]);
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(err.contains(&expected), "{err}");
        assert!(!err.contains(&format!("{config}: ")), "{err}");
    }
}

#[test]
fn lua_config_errors_expand_only_lua_abbreviations() {
    let home = TestHome::new();
    let check = |name: &str, code: &str, expected: &str| {
        std::fs::write(home.scratch.join(name), code).unwrap();
        let (status, out, err) = home.run(&["lua", "actions", "--config", name]);
        assert_eq!((status, out.as_str()), (1, ""));
        assert!(err.contains(&format!("{name}:{expected}")), "{err}");
    };
    check("init.lua", "error('...a:7: keep', 0)", " ...a:7: keep");
    for (keep, code) in [(52, "error('stop')"), (72, "local =")] {
        let exact = "x".repeat(keep);
        let literal = format!("...{exact}:7: keep");
        let script = format!("error('{literal}', 0)");
        check(&exact, &script, &format!(" {literal}"));
        check(&format!("é{}", &exact[1..]), code, "1: ");
    }
}

fn example() -> PathBuf {
    repo_root().join("examples/plugins/lua-journal")
}

#[test]
fn validate_reports_lua_grants_before_linking() {
    let home = TestHome::new();
    let plugin = repo_root().join("examples/plugins/lua-agent-bell");
    let out = home.run_ok(&["plugin", "validate", plugin.to_str().unwrap(), "--json"]);
    let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
    let script = &doc["plugins"][0]["startup"][0];
    assert_eq!(script["id"], "agent-bell");
    assert_eq!(
        script["lua"]["capabilities"]["exec"],
        serde_json::json!(["phux"])
    );
}

fn log_path(home: &TestHome) -> PathBuf {
    phux_plugin::startup_log::log_path(&home.scratch.join("state/phux"), ID, "journal")
}

/// The `journal` row of `phux plugin inspect`.
fn journal(server: &PrivateServer, home: &TestHome) -> serde_json::Value {
    let value = server.inspect(home);
    value["health"]["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|plugin| plugin["plugin_id"] == ID)
        .flat_map(|plugin| plugin["runtime"].as_array().cloned().unwrap_or_default())
        .find(|row| row["entry_id"] == "journal")
        .unwrap_or(serde_json::Value::Null)
}

fn wait_for<T>(what: &str, mut probe: impl FnMut() -> Option<T>, detail: impl Fn() -> String) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(value) = probe() {
            return value;
        }
        assert!(Instant::now() < deadline, "{what}\n{}", detail());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The pid of the running script, once it differs from `not`.
fn running_pid(server: &PrivateServer, home: &TestHome, not: Option<i64>) -> i64 {
    wait_for(
        "the journal script never ran",
        || {
            let row = journal(server, home);
            let pid = row["observed"]["pid"].as_i64()?;
            (row["activation"]["value"] == "running" && Some(pid) != not).then_some(pid)
        },
        || dump(server, home),
    )
}

fn log_text(home: &TestHome) -> String {
    std::fs::read_to_string(log_path(home)).unwrap_or_default()
}

fn wait_for_lines(server: &PrivateServer, home: &TestHome, needle: &str, count: usize) {
    wait_for(
        &format!("the log never had {count} lines with {needle:?}"),
        || (log_text(home).matches(needle).count() >= count).then_some(()),
        || dump(server, home),
    );
}

fn dump(server: &PrivateServer, home: &TestHome) -> String {
    format!(
        "journal: {}\nlog:\n{}\nserver log:\n{}",
        journal(server, home),
        log_text(home),
        std::fs::read_to_string(server.tmp.path().join("server.log")).unwrap_or_default()
    )
}

fn new_session(server: &PrivateServer, home: &TestHome, name: &str) {
    let (code, _, error) = home.run_with(&["new", "--empty", "--json", "-s", name], |cmd| {
        cmd.env("PHUX_SOCKET", &server.socket);
    });
    assert_eq!(code, 0, "phux new -s {name}: {error}");
}

fn kill(pid: i64) {
    let pid = i32::try_from(pid).expect("a pid");
    // SAFETY: `kill` has no memory-safety preconditions, and a positive pid
    // names one process: the script's, which the server just reported.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
}

fn link(home: &TestHome, dir: &Path) {
    home.run_ok(&["plugin", "link", dir.to_str().unwrap()]);
}

#[test]
fn the_example_event_script_runs_restarts_after_a_crash_and_shows_in_inspect() {
    let home = TestHome::new();
    let (code, out, error) = home.run(&["plugin", "validate", example().to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{error}");
    link(&home, &example());
    let server = PrivateServer::start(&home);

    let first = running_pid(&server, &home, None);
    wait_for_lines(&server, &home, "listening", 1);
    new_session(&server, &home, "lua-one");
    wait_for_lines(&server, &home, "session created lua-one", 1);

    kill(first);
    let second = running_pid(&server, &home, Some(first));
    wait_for_lines(&server, &home, "listening", 2);
    new_session(&server, &home, "lua-two");
    wait_for_lines(&server, &home, "session created lua-two", 1);
    // A fresh process: its count starts over.
    assert!(
        log_text(&home).contains("#1 session created lua-two"),
        "{}",
        dump(&server, &home)
    );
    assert_ne!(first, second);

    let (code, text, error) = home.run_with(&["plugin", "inspect", ID], |cmd| {
        cmd.env("PHUX_SOCKET", &server.socket);
    });
    assert_eq!(code, 0, "{error}");
    assert!(
        text.contains("journal") && text.contains("running"),
        "{text}"
    );

    let (code, text, error) = home.run_with(&["plugin", "log", "--startup", "journal"], |cmd| {
        cmd.env("PHUX_SOCKET", &server.socket);
    });
    assert_eq!(code, 0, "{error}");
    assert!(text.contains("session created lua-two"), "{text}");
}

#[test]
fn a_script_that_fails_at_load_backs_off_and_one_that_stops_stays_stopped() {
    let home = TestHome::new();
    let dir = home.scratch.join("lua-fail");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("broken.lua"), "error('broken on purpose')\n").unwrap();
    std::fs::write(
        dir.join("done.lua"),
        "rex.on('session_created', print)\nrex.stop(0)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("denied.lua"),
        "local result, err = rex.exec({ 'true' })\nprint(result, err)\nrex.stop(0)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("phux-plugin.toml"),
        "id = \"example.lua-fail\"\nname = \"Fail\"\nversion = \"0.1.0\"\n\
         min_phux_version = \"0.0.2\"\n\
         [[lua.scripts]]\nname = \"broken\"\npath = \"broken.lua\"\n\
         [[lua.scripts]]\nname = \"done\"\npath = \"done.lua\"\n\
         [[lua.scripts]]\nname = \"denied\"\npath = \"denied.lua\"\n",
    )
    .unwrap();
    link(&home, &dir);
    let server = PrivateServer::start(&home);
    let status = |entry: &str| {
        let value = server.inspect(&home);
        value["health"]["plugins"][0]["runtime"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["entry_id"] == entry).cloned())
            .map(|row| row["activation"]["value"].clone())
    };
    wait_for(
        "broken never backed off and done/denied never stopped",
        || {
            (status("broken")? == "backoff"
                && status("done")? == "stopped"
                && status("denied")? == "stopped")
                .then_some(())
        },
        || format!("{}", server.inspect(&home)),
    );
    let state = home.scratch.join("state/phux");
    let log = |entry| {
        std::fs::read_to_string(phux_plugin::startup_log::log_path(
            &state,
            "example.lua-fail",
            entry,
        ))
        .unwrap_or_default()
    };
    assert!(
        log("broken").contains("broken on purpose"),
        "{}",
        log("broken")
    );
    assert!(
        log("denied").contains("capability denied: exec"),
        "{}",
        log("denied")
    );
}

/// One `phux lua serve` and the pipes a client holds.
struct Served {
    child: std::process::Child,
    to: std::process::ChildStdin,
    from: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
}

impl Served {
    fn start(home: &TestHome) -> Self {
        let mut child = home
            .command(&["--socket", "absent.sock", "lua", "serve"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let to = child.stdin.take().unwrap();
        let from = std::io::BufRead::lines(std::io::BufReader::new(child.stdout.take().unwrap()));
        Self { child, to, from }
    }

    fn say(&mut self, line: &serde_json::Value) {
        std::io::Write::write_all(&mut self.to, format!("{line}\n").as_bytes()).unwrap();
    }

    fn hear(&mut self) -> serde_json::Value {
        serde_json::from_str(&self.from.next().unwrap().unwrap()).unwrap()
    }
}

#[test]
fn a_client_without_lua_runs_the_file_through_serve() {
    use serde_json::json;

    let home = TestHome::new();
    let init = home.config_toml().with_file_name("init.lua");
    std::fs::create_dir_all(init.parent().unwrap()).unwrap();
    std::fs::write(
        &init,
        r#"
        rex.action{ name = "greet", title = "Greet", run = function()
            local id = assert(rex.ui.pick{ title = "Who?", items = { { id = "a", title = "Ann" } } })
            rex.client.queue("pane.split", { direction = "right" })
            if id ~= "a" then error("no " .. id, 0) end
        end }
        rex.bind("ctrl+alt+g", "greet")
    "#,
    )
    .unwrap();
    let mut lua = Served::start(&home);

    // What is run while the file is read waits for it.
    lua.say(&json!({ "load": {} }));
    lua.say(&json!({ "run": { "id": 7, "name": "greet", "pane": "@1" } }));
    let loaded = lua.hear();
    assert_eq!(loaded["loaded"]["actions"][0]["name"], "greet", "{loaded}");
    assert_eq!(loaded["loaded"]["keys"][0]["runs"], "greet", "{loaded}");
    let key = loaded["loaded"]["keys"][0]["key"].clone();
    let ask = lua.hear();
    assert_eq!(ask["ask"]["items"][0]["label"], "Ann", "{ask}");
    lua.say(&json!({ "answer": { "id": ask["ask"]["id"], "picked": ["a"] } }));
    let wish = lua.hear();
    assert_eq!(
        (&wish["do"]["op"], &wish["do"]["to"], &wish["do"]["on"]),
        (&json!("split"), &json!("right"), &json!("@1")),
        "{wish}"
    );
    lua.say(&json!({ "did": { "id": wish["do"]["id"] } }));
    let done = lua.hear();
    assert_eq!(
        done,
        json!({ "done": { "id": 7, "name": "greet", "why": null } })
    );

    // A mistake says where, and the keys of the last good file stay.
    std::fs::write(&init, "\n\nrex.nothing.at.all()").unwrap();
    lua.say(&json!({ "load": {} }));
    let broken = lua.hear();
    let why = broken["loaded"]["error"].as_str().unwrap();
    assert!(why.contains("init.lua:3"), "{why}");
    lua.say(&json!({ "press": { "key": key } }));
    assert_eq!(lua.hear()["ask"]["title"], "Who?");

    let Served { mut child, to, .. } = lua;
    drop(to);
    assert!(child.wait().unwrap().success());
}
