//! Lua: what Rex's methods read, open, change and close.

use std::error::Error;
use std::io::{BufRead as _, BufReader};
use std::process::Stdio;
use std::sync::mpsc::channel;

use serde_json::{Value, json};

use crate::cli::{Said, phux, phux_command, with};
use crate::server::{SOON, Server, tell, until};

type Tested = Result<(), Box<dyn Error>>;

fn run(server: &Server, script: &str) -> Said {
    phux(server, &["lua", "do", "--json", "-e", script])
}

/// What a method answers.
fn call(server: &Server, method: &str, args: &str) -> Value {
    let script = format!("return assert(rex.call('{method}', {args}))");
    run(server, &script).json()
}

/// How `block:7` is typed elsewhere.
pub(super) fn id(at: &str) -> String {
    format!("block:{}", at.trim_start_matches('@'))
}

#[test]
fn a_script_that_names_a_server_wrongly_ends_there() {
    let server = Server::new();
    let said = run(&server, "local s = rex.server('typo'); return 1");
    assert_eq!(said.code, Some(1), "{said:?}");
    let all = format!("{}{}", said.out, said.err);
    assert!(all.contains("rex.server: unknown server"), "{all}");
}

#[test]
fn a_script_reads_every_session_and_what_is_in_it() -> Tested {
    let server = Server::new();
    let left = with(&server, "work", &["cat"]);
    let beside = [
        "spawn", "--json", "--target", "work", "--split", "vertical", "--", "cat",
    ];
    let right = phux(&server, &beside).json()["terminal_id"].to_string();
    let other = with(&server, "other", &["cat"]);
    let renamed = phux(&server, &["rename", &left, "left"]);
    assert_eq!(renamed.code, Some(0), "{renamed:?}");

    let listed = call(&server, "session.list", "{}");
    let sessions = listed["sessions"].as_array().ok_or("no list")?;
    let named = |name| sessions.iter().find(|session| session["label"] == name);
    let work = named("work").ok_or("no work")?["session_id"].clone();
    assert!(named("other").is_some(), "{listed}");

    // By its name, its id, and a block in it.
    let view = call(&server, "session.view", "{ session_id = 'work' }");
    assert_eq!(view["session_id"], work);
    let by_id = format!("{{ session_id = {work} }}");
    assert_eq!(call(&server, "session.view", &by_id), view);
    let by_block = format!("{{ block_id = '{}' }}", id(&right));
    assert_eq!(call(&server, "session.view", &by_block), view);

    let window = &view["windows"][0];
    assert_eq!(view["active_window_id"], window["window_id"]);
    let split = &window["layers"][0]["layout"]["split"];
    assert_eq!(split["before"]["block_id"], json!(id(&left)));
    assert_eq!(split["after"]["block_id"], json!(id(&right)));

    let blocks = call(&server, "session.list_blocks", "{ session_id = 'work' }");
    let first = json!({
        "block_id": id(&left),
        "label": "left",
        "creator_name": "com.superlogical.terminal",
        "flavor": "com.superlogical.terminal.shell",
        "kind": "phux.terminal/command",
        "placement": "placed",
        "window_id": window["window_id"],
    });
    let blocks = blocks["blocks"].as_array().ok_or("no blocks")?;
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    assert!(blocks.contains(&first), "{blocks:?}");

    let asked = format!("{{ queries = {{ 'left', '{other}', 'nobody' }} }}");
    let found = call(&server, "target.resolve", &asked);
    let status = |at: usize| found["results"][at]["status"].clone();
    assert_eq!([status(0), status(1)], ["resolved", "resolved"], "{found}");
    assert_eq!(status(2), "not_found");
    Ok(())
}

#[test]
fn a_script_hears_plainly_what_is_not_there() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let code = |method: &str, args: &str| {
        let script = format!("local _, why = rex.call('{method}', {args}); return why");
        let why = run(&server, &script).out;
        let code = why.trim_end().trim_end_matches(['"', ')']);
        code.rsplit('=').next().map(str::to_owned)
    };
    let nobody = "{ session_id = 'nobody' }";
    assert_eq!(
        code("session.view", nobody).as_deref(),
        Some("session_not_found")
    );
    assert_eq!(
        code("session.view", "{ block_id = 'block:999' }").as_deref(),
        Some("not_found")
    );
    assert_eq!(code("session.view", "{}").as_deref(), Some("bad_request"));
}

#[test]
fn a_script_sees_who_is_connected() {
    let server = Server::new();
    let status = call(&server, "server.status", "{}");
    let sessions = call(&server, "session.list", "{}")["sessions"]
        .as_array()
        .map(Vec::len);
    assert_eq!(
        status["session_count"].as_u64(),
        sessions.map(|all| all as u64)
    );
    assert!(status["pid"].is_number(), "{status}");
    let clients = call(&server, "client.list", "{}");
    assert_eq!(clients["clients"][0]["info"]["name"], "phux-lua");
}

/// Runs a script whose last line returns what the test looks at.
pub(super) fn told(server: &Server, script: &str) -> Value {
    let prelude = "local function call(method, args) return assert(rex.call(method, args)) end\n";
    let script = format!("{prelude}{script}");
    phux(server, &["lua", "do", "--json", "--all", "-e", &script]).json()
}

#[test]
fn a_script_makes_a_session_with_all_its_blocks() {
    let server = Server::new();
    let made = told(
        &server,
        r#"
        local cat = function(label)
          return { block = { label = label, options = { command = { "cat" } } } }
        end
        local made = call("session.create", { label = "made", initial_windows = {
          { window_label = "code", layout = { split = {
            direction = "vertical", ratio = 0.25, before = cat("top"), after = cat("low"),
          } } },
          { window_label = "logs", layout = cat("tail") },
        } })
        return { made = made, view = call("session.view", { session_id = made.session_id }) }
        "#,
    );
    let view = &made["view"];
    assert_eq!(view["label"], "made", "{made}");
    let labels = |at: usize| {
        let blocks = view["windows"][at]["layers"][0]["blocks"].as_array();
        let labels = blocks.map(|all| {
            all.iter()
                .map(|one| one["label"].clone())
                .collect::<Vec<_>>()
        });
        labels.unwrap_or_default()
    };
    assert_eq!(labels(0), ["top", "low"]);
    assert_eq!(labels(1), ["tail"]);
    let split = &view["windows"][0]["layers"][0]["layout"]["split"];
    assert_eq!(split["direction"], "vertical");
    assert_eq!(split["ratio"], 0.25);
    let windows = &made["made"]["initial_windows"];
    assert_eq!(windows[1]["window_id"], view["windows"][1]["window_id"]);
    assert_eq!(windows[0]["block_ids"].as_array().map(Vec::len), Some(2));
}

#[test]
fn a_script_splits_moves_swaps_and_resizes() {
    let server = Server::new();
    let first = id(&with(&server, "work", &["cat"]));
    let done = told(
        &server,
        &format!(
            r#"
        local s, first = "work", "{first}"
        local function order()
          local layout = call("session.view", {{ session_id = s }}).windows[1].layers[1].layout
          local split = layout.split
          return {{ split.before.block_id, split.after.block_id, split.ratio, split.split_id }}
        end
        local new = call("session.new_split", {{ session_id = s, anchor_id = first, ratio = 0.4,
          layout = {{ block = {{ options = {{ command = {{ "cat" }} }} }} }} }})
        local second = new.block_ids[1]
        local split = order()
        call("session.swap_blocks", {{ session_id = s, block_id = first, other_block_id = second }})
        local swapped = order()
        call("session.resize_pane", {{ session_id = s, before_block_id = second,
          after_block_id = first, direction = "horizontal", ratio = 0.7 }})
        local resized = order()
        local _, no = rex.call("session.resize_pane", {{ session_id = s, before_block_id = first,
          after_block_id = second, direction = "horizontal", ratio = 0.7 }})
        call("session.move_block", {{ session_id = s, block_id = first, anchor_block_id = second,
          side = "before" }})
        return {{ new = new, second = second, split = split, swapped = swapped,
          resized = resized, moved = order(), no = tostring(no) }}
        "#
        ),
    );
    let second = done["second"].clone();
    let sides = |when: &str| (done[when][0].clone(), done[when][1].clone());
    let first = json!(first);
    assert_eq!(sides("split"), (first.clone(), second.clone()), "{done}");
    assert_eq!(done["split"][2], 0.4);
    assert_eq!(done["new"]["split_ids"][0], done["split"][3]);
    assert_eq!(sides("swapped"), (second.clone(), first.clone()));
    assert_eq!(done["resized"][2], 0.7);
    assert!(done["no"].to_string().contains("not_found"), "{done}");
    assert_eq!(sides("moved"), (first, second));
}

#[test]
fn a_script_names_and_closes_things() {
    let server = Server::new();
    let block = id(&with(&server, "work", &["cat"]));
    with(&server, "taken", &["cat"]);
    let done = told(
        &server,
        &format!(
            r#"
        local block = "{block}"
        local at = {{ block_id = block }}
        local window = call("session.view", at).windows[1].window_id
        call("session.set_block_label", {{ block_id = block, label = "mine" }})
        call("session.set_window_label", {{ block_id = block, window_id = window, label = "tab" }})
        local _, taken = rex.call("session.set_label", {{ block_id = block, label = "taken" }})
        call("session.set_label", {{ block_id = block, label = "ours" }})
        local new = call("session.new_block", {{ session_id = "ours",
          options = {{ command = {{ "cat" }} }} }}).block_id
        local listed = call("session.list_blocks", {{ session_id = "ours" }}).blocks
        local tab = call("session.new_window", {{ session_id = "ours",
          layout = {{ block = {{ options = {{ command = {{ "cat" }} }} }} }} }})
        call("session.close_window", {{ session_id = "ours", window_id = tab.window_id }})
        call("block.close", {{ block_id = new }})
        local view = call("session.view", {{ session_id = "ours" }})
        local left = call("session.list_blocks", {{ session_id = "ours" }}).blocks
        call("session.destroy", {{ session_id = "ours" }})
        local names = {{}}
        for _, one in ipairs(call("session.list").sessions) do names[one.label] = true end
        return {{ view = view, taken = tostring(taken), listed = listed, left = left,
          names = names }}
        "#
        ),
    );
    assert!(done["taken"].to_string().contains("conflict"), "{done}");
    assert_eq!(done["view"]["windows"].as_array().map(Vec::len), Some(1));
    assert_eq!(done["view"]["windows"][0]["label"], "tab");
    assert_eq!(done["listed"].as_array().map(Vec::len), Some(2));
    assert_eq!(done["left"].as_array().map(Vec::len), Some(1));
    assert_eq!(done["left"][0]["label"], "mine");
    assert_eq!(done["names"]["ours"], Value::Null);
    assert_eq!(done["names"]["taken"], true);
}

#[test]
fn a_script_types_and_reads_what_a_terminal_shows() {
    let server = Server::new();
    let block = id(&with(&server, "work", &["cat"]));
    let done = told(
        &server,
        &format!(
            r#"
        local function term(method, args)
          args = args or {{}}
          args.block_id = "{block}"
          return call("com.superlogical.terminal." .. method, args)
        end
        local wrote = term("write", {{ data = "hello\r" }})
        local shown
        for _ = 1, 100 do
          shown = term("format").content
          if select(2, shown:gsub("hello", "")) == 2 then break end
          rex.sleep(0.05)
        end
        return {{ wrote = wrote, shown = shown, size = term("size"), process = term("process") }}
        "#
        ),
    );
    assert_eq!(done["wrote"]["bytes_written"], 6, "{done}");
    // Once as it was typed, and once as `cat` said it again.
    assert_eq!(done["shown"].to_string().matches("hello").count(), 2);
    assert!(done["size"]["columns"].as_u64() > Some(0), "{done}");
    assert_eq!(done["process"]["last_exit"], Value::Null);
}

#[test]
fn a_script_calls_what_a_creator_declares_but_nothing_that_cannot_be_undone() {
    let server = Server::new();
    let block = id(&with(&server, "work", &["cat"]));
    let done = told(
        &server,
        &format!(
            r#"
        local block = "{block}"
        local read = call("block.call", {{ block_id = block, method = "GET_SCREEN",
          format = "terminal.screen/1", args = {{ cells = false, format = 0 }} }})
        local _, no = rex.call("block.call", {{ block_id = block, method = "end",
          format = "terminal.signal/1", args = {{ signal = "terminate" }} }})
        return {{ lines = type(read.result.lines), no = tostring(no),
          left = #call("session.list_blocks", {{ block_id = block }}).blocks }}
        "#
        ),
    );
    assert_eq!(done["lines"], "table", "{done}");
    assert!(done["no"].to_string().contains("undone"), "{done}");
    assert_eq!(done["left"], 1);
}

/// The script sleeps meanwhile, and the next server knows only where it is.
#[test]
fn a_script_hears_only_of_what_closed_during_an_upgrade() {
    let server = Server::new();
    with(&server, "other", &["cat"]);
    let ends = with(&server, "ends", &["sh", "-c", "read go; exit 4"]);
    let at = with(&server, "work", &["cat"]);
    let script = r#"
        rex.on("block_closed", function(_, event) print("closed", event.block_id) end)
        rex.on("block_created", function() print("created") end)
        rex.on("session_created", function(_, event)
          print("session", event.session.label)
          if event.session.label == "last" then rex.stop(0) end
        end)
        rex.wait("terminal.bell", 0) -- From here on it hears.
        print("hears")
    "#;
    let mut child = phux_command(server.home.path(), &server.socket())
        .args(["lua", "do", "--all", "-e", script])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (told, lines) = channel();
    let out = BufReader::new(child.stdout.take().unwrap());
    std::thread::spawn(move || out.lines().try_for_each(|line| told.send(line.unwrap())));
    let next = || lines.recv_timeout(SOON).unwrap();
    assert_eq!(next(), "hears");
    tell(&child, libc::SIGSTOP);
    phux(&server, &["mv", &at, "other"]).ok();
    phux(&server, &["upgrade"]).ok();
    until("it has closed", || {
        let typed = phux(&server, &["send-keys", &ends, "Enter"]).code;
        (typed != Some(0)).then_some(())
    });
    phux(&server, &["new", "--json", "--empty", "-s", "more"]).ok();
    tell(&child, libc::SIGCONT);
    let mut told = [next(), next()];
    told.sort();
    assert_eq!(
        told,
        [format!("closed\t{}", id(&ends)), "session\tmore".to_owned()]
    );
    phux(&server, &["new", "--json", "--empty", "-s", "last"]).ok();
    assert_eq!(next(), "session\tlast");
    assert!(child.wait().unwrap().success());
}

/// Everything that happens to a block, in the order in which it did.
#[test]
fn a_script_hears_what_happens_in_every_session() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let done = told(
        &server,
        r#"
        local function wait(name, filter)
          local event, context = rex.wait(name, filter or {}, 20)
          assert(event, name)
          return event, context
        end
        rex.wait("terminal.bell", 0) -- From here on it hears.
        local said = [[stty -echo; printf '\033]2;ready\007'; read go; printf '\007'; read go; exit 3]]
        local s = call("session.create", { label = "made", initial_windows = { {
          window_label = "tab", layout = { block = { options = { command = { "sh", "-c", said } } } },
        } } })
        local block = s.initial_windows[1].block_ids[1]
        local go = function()
          call("com.superlogical.terminal.write", { block_id = block, data = "\r" })
        end
        local made = wait("session_created")
        local new = wait("block_created")
        local window = wait("window_created")
        wait("terminal.title_changed", { title = "ready", block_id = block })
        go()
        local _, bell = wait("terminal.bell")
        go()
        local exit = wait("terminal.child_exited", { block_id = block })
        local closed = wait("block_closed")
        call("session.destroy", { session_id = s.session_id })
        return { s = s, block = block, made = made, window = window, new = new, bell = bell,
          exit = exit, closed = closed, gone = wait("session_destroyed") }
        "#,
    );
    let session = &done["s"]["session_id"];
    assert_eq!(done["made"]["session"]["label"], "made", "{done}");
    assert_eq!(done["made"]["session"]["session_id"], *session);
    assert_eq!(done["window"]["label"], "tab");
    assert_eq!(done["new"]["block_id"], done["block"]);
    assert_eq!(done["bell"]["block_id"], done["block"]);
    assert_eq!(done["bell"]["session_id"], *session);
    assert_eq!(done["exit"]["exit_code"], 3);
    assert_eq!(done["closed"]["block_id"], done["block"]);
    assert_eq!(done["gone"]["session_id"], *session);
}

#[test]
fn a_script_keeps_values_and_hears_when_they_change() {
    let server = Server::new();
    let block = with(&server, "work", &["cat"]);
    let script = r#"
        local block = "BLOCK"
        rex.wait("phux.data_changed", 0) -- From here on it hears.
        local get = function(at) return call("phux.data.get", at) end
        local none = get({ key = "test/a" })
        call("phux.data.set", { key = "test/a", value = "one", revision = 0 })
        call("phux.data.set", { key = "test/b", value = { two = 2 } })
        call("phux.data.set", { key = "test/a", value = "of the block", block_id = block })
        local _, stale = rex.call("phux.data.set", { key = "test/a", value = "x", revision = 0 })
        local all = call("phux.data.list", { prefix = "test/" }).values
        call("phux.data.set", { key = "test/a" })
        local heard = {}
        for i = 1, 4 do
          local event, ctx = rex.wait("phux.data_changed", {}, 20)
          assert(event, i)
          heard[i] = { event.key, event.revision, ctx.block_id or "server" }
        end
        return { none = none, all = all, stale = stale, heard = heard,
          of_block = get({ key = "test/a", block_id = block }), gone = get({ key = "test/a" }) }
        "#;
    let done = told(&server, &script.replace("BLOCK", &id(&block)));
    let none = json!({ "key": "test/a", "revision": 0 });
    assert_eq!([&done["none"], &done["gone"]], [&none, &none], "{done}");
    let one = json!({ "key": "test/a", "value": "one", "revision": 1 });
    let two = json!({ "key": "test/b", "value": r#"{"two":2}"#, "revision": 2 });
    assert_eq!(done["all"], json!([one, two]));
    assert!(done["stale"].to_string().contains("conflict"), "{done}");
    assert_eq!(done["of_block"]["value"], "of the block");
    let heard = json!([
        ["test/a", 1, "server"],
        ["test/b", 2, "server"],
        ["test/a", 3, id(&block)],
        ["test/a", 0, "server"],
    ]);
    assert_eq!(done["heard"], heard);
}
