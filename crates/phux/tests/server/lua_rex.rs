//! What only phux in Blood has of Rex: what programs say of themselves, layers, and the command `rex`.
//! Every other phux returns before a test begins.

use std::process::Stdio;
use std::time::Instant;

use phux_protocol::v2::client::Showing;
use phux_protocol::v2::{Change, SessionKey, ToClient};
use serde_json::{Value, json};

use crate::cli::{Said, phux, phux_command, shows, with};
use crate::client::{Client, same};
use crate::lua::{id, told};
use crate::server::{SOON, Server, until};

fn is_in_blood() -> bool {
    std::env::var_os("PHUX_TEST_NO_RUST").is_some()
}

/// A program that tells what it does, and then what it did, as agents do with OSC 7501.
const REPORTS: &str = r#"
    local say = [[s() { printf '\033]7501;%s\033\\' "$1"; }; read x
        s state=working:app=cargo:progress=42; s id=build:state=blocked:kind=permission
        printf '\033]9;4;1;30\033\\'; read x
        s state=clear:id=build; read x; exit 3]]
    local b = call("session.create", { label = "says", initial_windows = { { layout = {
      block = { options = { command = { "sh", "-c", say } } } } } } }).initial_windows[1].block_ids[1]
    local T = "com.superlogical.terminal."
    local function go() call(T .. "write", { block_id = b, data = "\r" }) end
    local function wait(name, filter)
      local event = rex.wait(name, filter or {}, 20)
      assert(event, name)
      return event
    end
    rex.wait("terminal.bell", 0) -- From here on it hears.
"#;

#[test]
fn a_script_hears_what_a_program_says_of_itself_until_it_ends() {
    if !is_in_blood() {
        return;
    }
    let server = Server::new();
    let text = r#"
        go()
        local came = wait("terminal.program_status_changed", { id = "build" })
        local bar = wait("terminal.progress_report")
        local all = call(T .. "program_status", { block_id = b }).records
        go()
        local cleared = wait("terminal.program_status_removed")
        go()
        local ended = wait("terminal.program_status_removed", { reason = "child_exited" })
        return { came = came, bar = bar, all = all, cleared = cleared, ended = ended,
          code = wait("terminal.child_exited").exit_code }
    "#;
    let done = told(&server, &format!("{REPORTS}{text}"));
    let build = &done["came"]["record"];
    assert_eq!(
        (&build["state"], &build["kind"], &build["effective_app"]),
        (&json!("blocked"), &json!("permission"), &json!("cargo")),
        "{done}"
    );
    assert_eq!(done["bar"], json!({ "state": "set", "progress": 30 }));
    let (root, below) = (&done["all"][0], &done["all"][1]);
    assert_eq!((&root["progress"], &root["id"]), (&json!(42), &Value::Null));
    assert_eq!(below["id"], "build");
    assert!(root["owner"]["pid"].as_i64().unwrap() > 1, "{done}");
    assert_eq!(
        done["cleared"],
        json!({ "ids": ["build"], "reason": "clear" })
    );
    assert_eq!(done["ended"]["ids"], json!([""]));
    assert_eq!(done["code"], 3);
}

#[test]
fn a_layer_is_over_its_window_until_it_is_closed() {
    if !is_in_blood() {
        return;
    }
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let done = told(
        &server,
        r#"
        local at = { session_id = call("session.list").sessions[1].session_id }
        for _, one in ipairs(call("session.list").sessions) do
          if one.label == "work" then at.session_id = one.session_id end
        end
        local function with(more) more.session_id = at.session_id return more end
        local function layers() return call("session.view", at).windows[1].layers end
        local cat = { block = { options = { command = { "cat" } } } }
        local under = call("session.new_layer", with({ bounds = { 0, 0, 0.5, 0.5 }, layout = cat }))
        local over = call("session.new_layer", with({ bounds = { 0.1, 0.1, 0.8, 0.8 }, layout = cat }))
        call("session.set_layer_state", with({ layer_id = over.layer_id, state = "minimized" }))
        call("session.raise_layer", with({ layer_id = under.layer_id }))
        local two = layers()
        local _, wrong = rex.call("session.resize_layer", with({ layer_id = over.layer_id, bounds = { 0.5, 0, 0.9, 1 } }))
        call("session.close_layer", with({ layer_id = under.layer_id }))
        local window = call("session.view", at).windows[1]
        local root = window.layers[1].layout.block_id
        local beside = call("session.new_split", with({ anchor_id = root, layout = cat }))
        root = call("session.view", at).windows[1].layers[1].layout.split.split_id
        call("session.new_split", with({ anchor_id = root, direction = "vertical", ratio = 0.9, layout = cat }))
        return { two = two, over = over.layer_id, under = under.layer_id, wrong = tostring(wrong),
          one = window.layers, whole = layers()[1].layout }
        "#,
    );
    let two = done["two"].as_array().unwrap();
    assert_eq!(two.len(), 3, "{done}");
    assert_eq!(
        (&two[1]["layer_id"], &two[1]["state"]),
        (&done["over"], &json!("minimized"))
    );
    assert_eq!(
        (&two[2]["layer_id"], &two[2]["kind"]),
        (&done["under"], &json!("floating"))
    );
    assert!(done["wrong"].as_str().unwrap().contains("bad_request"));
    assert_eq!(done["one"].as_array().unwrap().len(), 2);
    // The last one is below everything that was there.
    let split = &done["whole"]["split"];
    assert_eq!(split["direction"], "vertical", "{done}");
    assert_eq!(split["before"]["split"]["direction"], "horizontal");
}

/// A script that starts `rex` gets the one of phux.
fn rex(server: &Server, args: &[&str]) -> Said {
    let words = [&["rex"], args].concat();
    let words = json!({ "words": words }).to_string();
    let text = "return assert(rex.exec(rex.args.words))";
    let ran = phux(
        server,
        &["lua", "do", "--json", "-e", text, "--args", &words],
    )
    .json();
    Said {
        code: ran["code"]
            .as_i64()
            .map(|code| i32::try_from(code).unwrap()),
        out: ran["stdout"].as_str().unwrap().to_owned(),
        err: ran["stderr"].as_str().unwrap().to_owned(),
    }
}

/// A script has nothing to look at, so it asks who does.
#[test]
fn a_client_is_asked_to_show_what_a_script_focuses() {
    if !is_in_blood() {
        return;
    }
    let server = Server::new();
    let block = id(&with(&server, "work", &["cat"]));
    let focus = format!(
        "local _, no = rex.call('session.focus_block', {{ block_id = '{block}' }}); return tostring(no)"
    );
    assert!(
        told(&server, &focus).to_string().contains("needs_client"),
        "nobody is there"
    );
    let mut client = Client::new(&server.socket());
    let view = client.host_view();
    let line = view.sessions.iter().find(|one| one.session.name == "work");
    let session: SessionKey = same(&line.unwrap().session.key);
    client.watch(same(&session));
    client.send(Showing {
        session: Some(session),
        tab: None,
        block: None,
        zoomed: None,
        visible: None,
    });
    assert_eq!(told(&server, &focus), json!("nil"));
    let end = Instant::now() + SOON;
    loop {
        assert!(Instant::now() < end, "nobody asks it");
        if let ToClient::EventSent(sent) = client.hear()
            && let Some(Change::Show { .. }) = sent.event.change.known()
        {
            break;
        }
    }
}

#[test]
fn the_command_rex_does_what_rex_does_and_ends_with_its_codes() {
    if !is_in_blood() {
        return;
    }
    let server = Server::new();
    let block = id(&with(&server, "work", &["cat"]));
    let ran = rex(
        &server,
        &["run", "-s", "work", "--wait", "--", "sh", "-c", "exit 3"],
    );
    assert_eq!(ran.code, Some(3), "{ran:?}");
    assert!(ran.out.starts_with("block:"));
    assert_eq!(
        rex(&server, &["--autostart=false", "send", "-b", &block, "007"]).code,
        Some(0)
    );
    assert_eq!(
        rex(&server, &["send-key", "-b", &block, "enter"]).code,
        Some(0)
    );
    shows(&server, &block.replace("block:", "@"), "007\n007");
    assert!(
        rex(&server, &["capture", "-b", &block])
            .out
            .starts_with("007\n007\n")
    );
    assert_eq!(rex(&server, &["capture", "-b", "nope"]).code, Some(3));
    assert_eq!(rex(&server, &["nope"]).code, Some(2));
    rex(&server, &["new", "other", "--", "cat"]);
    assert_eq!(rex(&server, &["kill", "other", "nope"]).code, Some(3));
    assert!(rex(&server, &["ls"]).out.contains("other"));
    assert_eq!(rex(&server, &["kill", "other"]).code, Some(0));
    assert!(!rex(&server, &["ls"]).out.contains("other"));
}

/// What is pasted cannot end its own paste, and a program that never asked for the
/// marks around one gets none.
#[test]
fn what_a_script_pastes_is_one_paste() {
    if !is_in_blood() {
        return;
    }
    let server = Server::new();
    let plain = with(&server, "plain", &["cat", "-v"]);
    let asks = with(
        &server,
        "asks",
        &["sh", "-c", "printf '\\033[?2004hready'; exec cat -v"],
    );
    shows(&server, &asks, "ready");
    for pane in [&plain, &asks] {
        let block = id(pane);
        let paste = format!(
            r#"call("block.event", {{ block_id = "{block}", event = {{ type = "paste", payload = {{ text = "one\27[201~two" }} }} }}); return true"#
        );
        told(&server, &paste);
        phux(&server, &["send-keys", pane, "Enter"]).ok();
    }
    shows(&server, &plain, "two");
    shows(&server, &asks, "^[[200~one");
    let seen = phux(&server, &["snapshot", &plain]).out;
    assert!(!seen.contains("200~"), "{seen}");
    let seen = phux(&server, &["snapshot", &asks]).out;
    assert!(seen.contains("[201~two^[[201~"), "{seen}");
    assert!(!seen.contains("one^[[201~"), "{seen}");
}

/// A program that never stops to report is no reason to let go of somebody who reads
/// slowly, and what it said last is there.
#[test]
fn a_flood_of_reports_drowns_nobody() {
    if !is_in_blood() {
        return;
    }
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let mut client = Client::new(&server.socket());
    let view = client.host_view();
    let line = view.sessions.iter().find(|one| one.session.name == "work");
    client.watch(same(&line.unwrap().session.key));
    let flood = r#"
        m=$(head -c 1500 /dev/zero | tr '\0' a | base64 | tr -d '\n'); n=0
        while [ $n -lt 20000 ]; do n=$((n + 1))
        printf '\033]7501;state=working:id=r%d:msg=%s\033\\' $((n % 250)) "$m"; done
        printf '\033]7501;state=done:id=last\033\\over'; exec cat"#;
    let pane = with(&server, "flood", &["sh", "-c", flood]);
    shows(&server, &pane, "over");
    let asks = format!(
        r#"return call("com.superlogical.terminal.program_status", {{ block_id = "{}" }}).records"#,
        id(&pane)
    );
    let all = told(&server, &asks);
    assert!(
        all.as_array()
            .unwrap()
            .iter()
            .any(|one| one["id"] == "last"),
        "the last is not there"
    );
    // It read nothing all the while.
    client.host_view();
}

/// Plugins know a second copy of themselves by the name that the first one took.
#[test]
fn a_script_keeps_its_name_over_an_upgrade() {
    if !is_in_blood() {
        return;
    }
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let text = "rex.on('terminal.bell', function() end); rex.call('client.set_label', { label = 'my-pond' }); print('named')";
    let mut script = phux_command(server.home.path(), &server.socket())
        .args(["lua", "do", "--all", "-e", text])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let asks = "local n = 0 for _, one in ipairs(call('client.list').clients) do if one.info.label == 'my-pond' then n = n + 1 end end return n > 0";
    let is_there = || (told(&server, asks) == json!(true)).then_some(());
    until("it has its name", is_there);
    phux(&server, &["upgrade"]).ok();
    until("it has its name again", is_there);
    script.kill().unwrap();
    script.wait().unwrap();
}
