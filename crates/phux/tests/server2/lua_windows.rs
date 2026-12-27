//! Lua on a 2.0 server: windows, the blocks in and outside of them, and what a
//! script can't do from there.

use serde_json::{Value, json};

use crate::cli::{phux, phux_at, with};
use crate::lua::{id, told};
use crate::server::Server;

const CAT: &str = "local cat = { block = { options = { command = { 'cat' } } } }\n";

fn script(server: &Server, text: &str) -> Value {
    told(server, &format!("{CAT}{text}"))
}

#[test]
fn a_block_is_in_no_window_until_a_script_moves_it_there() {
    let server = Server::new();
    let done = script(
        &server,
        r#"
        local s = call("session.create", { label = "made", initial_windows = { { layout = {
          split = { direction = "vertical", ratio = 0.25, before = cat, after = cat } } } } })
        local at = { session_id = s.session_id }
        local view = call("session.view", at)
        local spare = call("session.new_block", { session_id = s.session_id, label = "spare",
          options = { command = { "cat" } } }).block_id
        local function find()
          for _, one in ipairs(call("session.list_blocks", at).blocks) do
            if one.block_id == spare then return one end
          end
        end
        local loose = find()
        local moved = call("session.move_block", { session_id = s.session_id, block_id = spare,
          anchor_block_id = s.initial_windows[1].block_ids[1], direction = "horizontal",
          side = "before" })
        local top = call("session.view", at).windows[1].layers[1].layout.split.before
        return { view = view, spare = spare, loose = loose, moved = moved, placed = find(),
          top = top }
        "#,
    );
    let split = &done["view"]["windows"][0]["layers"][0]["layout"]["split"];
    assert_eq!(split["before"]["rect"], json!([0, 0, 1, 0.25]), "{done}");
    assert_eq!(split["after"]["rect"], json!([0, 0.25, 1, 0.75]));
    assert_eq!(done["loose"]["placement"], "detached");
    assert_eq!(done["loose"]["label"], "spare");
    assert_eq!(done["loose"]["window_id"], Value::Null);
    assert_eq!(done["placed"]["placement"], "placed");
    let top = &done["top"]["split"];
    assert_eq!(top["direction"], "horizontal", "{done}");
    assert_eq!(top["before"]["block_id"], done["spare"]);
    assert_eq!(done["moved"]["created_split_id"], top["split_id"]);
}

/// A block behind another is in its window too. A locked window refuses
/// before any of its blocks ends.
#[test]
fn a_script_closes_a_window_with_what_is_stacked_in_it_or_not_at_all() {
    let server = Server::new();
    let front = with(&server, "work", &["cat"]);
    let made = ["spawn", "--json", "--target", "work", "--", "cat"];
    let behind = format!("@{}", phux(&server, &made).json()["terminal_id"]);
    phux(&server, &["slot", "add", &behind, "--to", &front]).ok();
    let look = r#"
        local at = { session_id = "work" }
        local before = call("session.list_blocks", at).blocks
        local window = before[1].window_id
        local _, no = rex.call("session.close_window", { session_id = "work", window_id = window })
        local after, view = call("session.list_blocks", at).blocks, call("session.view", at)
        return { before = before, no = tostring(no), after = after, left = #after,
          label = view.label, windows = #view.windows, shown = view.active_window_id }
        "#;
    phux(&server, &["lock", &front]).ok();
    let locked = script(&server, look);
    let blocks = locked["before"].as_array().map(Vec::len);
    assert_eq!(blocks, Some(2), "{locked}");
    assert_eq!(
        locked["before"][0]["window_id"],
        locked["before"][1]["window_id"]
    );
    assert!(locked["no"].to_string().contains("locked"), "{locked}");
    assert_eq!(locked["after"], locked["before"]);

    phux(&server, &["unlock", &front]).ok();
    let closed = script(&server, look);
    assert_eq!(closed["no"], "nil", "{closed}");
    assert_eq!(closed["left"], 0);
    assert_eq!(closed["label"], "work", "the session stays");
    assert_eq!(closed["windows"], 0);
    assert_eq!(closed["shown"], Value::Null);
}

#[test]
fn a_script_hears_of_a_window_and_of_what_runs_in_front() {
    let server = Server::new();
    let shell = id(&with(&server, "work", &["sh", "-i"]));
    let text = r#"
        local block = "BLOCK"
        local function wait(name, filter)
          local event = rex.wait(name, filter or {}, 20)
          assert(event, name)
          return event
        end
        local function write(data)
          call("com.superlogical.terminal.write", { block_id = block, data = data })
        end
        for _ = 1, 200 do
          local front = call("com.superlogical.terminal.process", { block_id = block }).foreground
          if front and front.name == "sh" then break end
          rex.sleep(0.05)
        end
        rex.wait("terminal.bell", 0) -- From here on it hears.
        write("cat\r")
        local ran = wait("terminal.process_changed", { block_id = block })
        write("\4")
        local back = wait("terminal.process_changed", { block_id = block })
        local window = call("session.new_window", { session_id = "work", layout = cat }).window_id
        call("session.set_window_label", { session_id = "work", window_id = window, label = "b" })
        local named = wait("window_label_changed")
        call("session.close_window", { session_id = "work", window_id = window })
        return { ran = ran, back = back, window = window, named = named,
          closed = wait("window_closed") }
        "#;
    let done = script(&server, &text.replace("BLOCK", &shell));
    assert_eq!(done["ran"]["foreground"]["name"], "cat", "{done}");
    assert_eq!(done["back"]["foreground"]["name"], "sh");
    assert_eq!(done["named"]["label"], "b");
    assert_eq!(done["named"]["window_id"], done["window"]);
    assert_eq!(done["closed"]["window_id"], done["window"]);
}

#[test]
fn a_script_is_told_what_needs_a_client_and_that_no_server_is_there() {
    let server = Server::new();
    let ask =
        |method: &str| format!("local _, no = rex.call('{method}', {{}}); return tostring(no)");
    let focus = told(&server, &ask("session.focus_block"));
    assert!(focus.to_string().contains("needs_client"), "{focus}");
    let nowhere = server.home.path().join("nowhere").join("phux2.sock");
    let list = ask("session.list");
    let alone = phux_at(
        server.home.path(),
        &nowhere,
        &["lua", "do", "--json", "-e", &list],
    );
    let alone = alone.json();
    assert!(alone.to_string().contains("no_server"), "{alone}");
}
