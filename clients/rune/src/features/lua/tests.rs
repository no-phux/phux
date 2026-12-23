//! An `init.lua` in a real window: its actions in the palette, its keys in
//! the keymap, and its questions in the window's own sheet.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use phux_lua::client::{ClientOp, Direction};
use rune::{Key, KeyEvent, Mods, Runtime};

use crate::desk::Desk;
use crate::keys::{Keymap, Shortcut, command, display};
use crate::palette::Target;
use crate::test_support::{GALLERY, SCALE};

const INIT: &str = r#"
rex.action{ name = "greet", title = "Greet From Lua", run = function()
  local id, why = rex.ui.pick{ title = "Pick a greeting", items = {
    { id = "hi", title = "Hi", subtitle = "short" },
    { id = "hello", title = "Hello", detail = "longer" },
  } }
  rex.log("warn", "picked " .. tostring(id or why))
end }
rex.action{ name = "quiet", title = "Quiet Lua Action", run = function() end }
rex.bind("ctrl+alt+g", "greet")
rex.bind("ctrl+alt+i", function()
  local name, why = rex.ui.input{ title = "Your name", placeholder = "Ada" }
  rex.log("warn", "hello " .. tostring(name or why))
end)
rex.bind("ctrl+alt+s", "pane.split", { direction = "right" })
rex.bind("resize/h", "greet")
"#;

/// Pump the worker's requests into the window until `done`.
fn until(rt: &mut Runtime<Desk>, what: &str, done: impl Fn(&Desk) -> bool) {
    let start = Instant::now();
    while !done(&rt.state) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "waited too long for {what}; the notice: {:?}",
            notice(&rt.state)
        );
        // A key is queued until a frame delivers it.
        rt.frame(1.0 / 60.0);
        rt.update_if(|d, _| crate::features::before_poll(d));
        std::thread::sleep(Duration::from_millis(5));
    }
    rt.frame(0.0);
}

/// Keep the file alive until the worker has loaded it.
fn window(source: &str) -> Runtime<Desk> {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("init.lua");
    std::fs::write(&path, source).expect("init.lua");
    let mut rt = crate::test_support::live::live(
        crate::test_support::window(),
        GALLERY,
        rune::Env::new(true, SCALE),
    );
    rt.update(move |d, _| super::state::start(d, path, Arc::new(|| {})));
    until(&mut rt, "the file to load", |d| {
        d.features.lua.loaded.is_some()
    });
    rt
}

fn notice(desk: &Desk) -> Option<&str> {
    desk.notice.as_ref().map(|n| n.text.as_str())
}

const fn ctrl_alt(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            ctrl: true,
            alt: true,
            shift: false,
            // Off macOS, Rune reports Ctrl as `cmd` too.
            cmd: !cfg!(target_os = "macos"),
            logo: false,
        },
    }
}

const fn plain(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods {
            ctrl: false,
            alt: false,
            shift: false,
            cmd: false,
            logo: false,
        },
    }
}

fn asking(desk: &Desk) -> bool {
    super::prompt::shown(desk)
}

#[test]
fn a_lua_action_is_a_palette_row_with_its_key() {
    let mut rt = window(INIT);
    rt.update(|d, _| d.toggle_palette());
    let hits = rt.state.palette_hits();
    let row = hits
        .iter()
        .find(|hit| hit.item.target == Target::Feature("lua:greet".to_owned()))
        .expect("the palette lists the Lua action");
    assert_eq!(row.item.title, "Greet From Lua");
    assert_eq!(row.item.kind, "action");
    assert_eq!(
        row.item.detail,
        display("ctrl+alt+g"),
        "the row shows its key"
    );
    let quiet = hits
        .iter()
        .find(|hit| hit.item.target == Target::Feature("lua:quiet".to_owned()))
        .expect("an unbound action is listed too");
    assert_eq!(quiet.item.detail, "Lua");
}

#[test]
fn picking_the_palette_row_runs_the_action() {
    let mut rt = window(INIT);
    rt.update(|d, tx| {
        d.toggle_palette();
        d.palette_query.replace_text("greet");
        d.palette_edited();
        d.palette_run_target(Target::Feature("lua:greet".to_owned()), tx);
    });
    until(&mut rt, "the action's question", asking);
    assert!(rt.find("lua-dialogue").is_some(), "the sheet is drawn");
}

#[test]
fn a_lua_key_runs_its_action_and_the_pick_is_the_window_sheet() {
    let mut rt = window(INIT);
    rt.key(ctrl_alt('g'));
    until(&mut rt, "the action's question", asking);
    assert!(rt.find("lua-dialogue").is_some(), "the sheet is drawn");
    assert!(rt.find("lua-choice-0").is_some() && rt.find("lua-choice-1").is_some());
    rt.key(plain(Key::Down));
    rt.key(plain(Key::Enter));
    until(&mut rt, "the action's answer", |d| {
        notice(d) == Some("picked hello")
    });
    assert!(!asking(&rt.state), "the sheet leaves with its answer");
}

fn edit(rt: &mut Runtime<Desk>, value: &str) {
    rt.update(|d, _| {
        let edit = &mut d.features.lua.asking.as_mut().expect("open sheet").edit;
        edit.clear();
        edit.insert(value);
    });
}

fn multi_pick() -> Runtime<Desk> {
    let mut rt = window(
        r#"
rex.bind("ctrl+alt+g", function()
  local ids = rex.ui.pick{ title = "Fruit", multiple = true, items = {
    { id = "a", title = "Apple" }, { id = "b", title = "Kiwi" },
  } }
  rex.log("warn", "picked " .. table.concat(ids, ","))
end)
"#,
    );
    rt.key(ctrl_alt('g'));
    until(&mut rt, "the multi-select sheet", asking);
    rt
}

#[test]
fn unmatched_multiple_waits_for_a_choice() {
    let mut rt = multi_pick();
    edit(&mut rt, "kiz");
    rt.key(plain(Key::Enter));
    rt.frame(0.0);
    assert!(asking(&rt.state));
    edit(&mut rt, "ki");
    rt.key(plain(Key::Enter));
    until(&mut rt, "the highlighted ID", |d| {
        notice(d) == Some("picked b")
    });
}

#[test]
fn unmatched_multiple_still_returns_hidden_ticks() {
    let mut rt = multi_pick();
    rt.key(plain(Key::Tab));
    rt.frame(0.0);
    edit(&mut rt, "peach");
    rt.key(plain(Key::Enter));
    until(&mut rt, "the hidden ID", |d| notice(d) == Some("picked a"));
}

#[test]
fn filtered_ticks_return_in_list_order() {
    use crate::test_support::drive::{settle, tap};

    let mut rt = multi_pick();
    edit(&mut rt, "ki");
    settle(&mut rt);
    tap(&mut rt, "lua-choice-0", 1.0);
    assert!(crate::ui::shows(&rt, "✓ Kiwi"));
    // Tab navigates controls when the row, rather than the query, has focus.
    tap(&mut rt, "lua-query", 2.0);
    edit(&mut rt, "app");
    rt.key(plain(Key::Tab));
    rt.frame(0.0);
    assert!(crate::ui::shows(&rt, "✓ Apple"));
    edit(&mut rt, "peach");
    rt.key(plain(Key::Enter));
    rt.frame(0.0);
    assert!(!asking(&rt.state), "Enter submits the hidden checks");
    until(&mut rt, "hidden IDs in list order", |d| {
        notice(d) == Some("picked a,b")
    });
}

#[test]
fn typing_narrows_the_pick() {
    let mut rt = window(INIT);
    rt.key(ctrl_alt('g'));
    until(&mut rt, "the action's question", asking);
    edit(&mut rt, "longer");
    rt.key(plain(Key::Enter));
    until(&mut rt, "the action's answer", |d| {
        notice(d) == Some("picked hello")
    });
}

#[test]
fn escape_cancels_the_question() {
    let mut rt = window(INIT);
    rt.key(ctrl_alt('g'));
    until(&mut rt, "the action's question", asking);
    rt.key(plain(Key::Escape));
    until(&mut rt, "the cancel", |d| {
        notice(d) == Some("picked cancelled")
    });
}

#[test]
fn a_function_key_asks_for_text() {
    let mut rt = window(INIT);
    rt.key(ctrl_alt('i'));
    until(&mut rt, "the key's question", asking);
    assert!(
        rt.find("lua-submit").is_some(),
        "an input submits with a button"
    );
    edit(&mut rt, "Ada");
    rt.key(plain(Key::Enter));
    until(&mut rt, "the key's answer", |d| {
        notice(d) == Some("hello Ada")
    });
}

#[test]
fn a_window_op_while_disconnected_fails_instead_of_waiting() {
    let mut rt = window(INIT);
    rt.key(ctrl_alt('s'));
    until(&mut rt, "the op's failure", |d| {
        notice(d).is_some_and(|n| n.starts_with("pane.split:") && n.contains("no_client"))
    });
}

#[test]
fn lua_keys_take_built_in_chords_but_not_rune_keys() {
    let rt = window(INIT);
    let keys = &rt.state.features.keys;
    let chord = |c| {
        let event = ctrl_alt(c);
        crate::keys::event_chord(&event.key, event.mods, None, None).expect("a chord")
    };
    assert_eq!(
        keys.plugin(chord('g')),
        Some(&("lua".into(), "greet".into()))
    );
    assert_eq!(
        keys.plugin(chord('i')),
        Some(&("lua".into(), "key:ctrl+alt+i".into())),
        "a function binding runs by its key"
    );
    assert_eq!(
        keys.plugin(chord('s')),
        Some(&("lua".into(), "key:ctrl+alt+s".into())),
        "a binding with arguments runs by its key"
    );
    assert!(
        rt.state
            .features
            .lua
            .loaded
            .as_ref()
            .is_some_and(|l| l.bindings.len() == 4),
        "a mode binding is read, and left out of the window's keymap"
    );
}

#[test]
fn bind_plugin_takes_a_built_in_chord_and_rune_keys_win() {
    let new_terminal = command(Shortcut::NewTerminal).unwrap().chords()[0];
    let mut keys = Keymap::default();
    keys.bind_plugin(&new_terminal.accelerator(), "lua", "mine");
    assert_eq!(
        keys.plugin(new_terminal),
        Some(&("lua".into(), "mine".into()))
    );
    assert_eq!(
        keys.action(new_terminal),
        None,
        "the command gives the chord up"
    );

    let mut explicit = Keymap::new(
        &BTreeMap::from([(new_terminal.accelerator(), "close-tab".into())]),
        true,
    );
    explicit.bind_plugin(&new_terminal.accelerator(), "lua", "mine");
    assert_eq!(explicit.plugin(new_terminal), None);
    assert_eq!(explicit.action(new_terminal), Some(Shortcut::CloseTab));

    let mut unbound = Keymap::default();
    unbound.unbind_default(&new_terminal.accelerator());
    assert_eq!(unbound.action(new_terminal), None);
    assert_eq!(unbound.plugin(new_terminal), None);
}

#[test]
fn rex_client_ops_are_the_windows_commands() {
    use super::ops::shortcut;
    assert_eq!(
        shortcut(&ClientOp::Split(Direction::Left)),
        Some(Shortcut::SplitRight)
    );
    assert_eq!(
        shortcut(&ClientOp::Split(Direction::Down)),
        Some(Shortcut::SplitDown)
    );
    assert_eq!(
        shortcut(&ClientOp::Focus(Direction::Up)),
        Some(Shortcut::FocusUp)
    );
    assert_eq!(shortcut(&ClientOp::GotoTab(3)), Some(Shortcut::Tab(3)));
    assert_eq!(shortcut(&ClientOp::GotoTab(12)), None);
    assert_eq!(shortcut(&ClientOp::Palette), Some(Shortcut::Palette));
    assert_eq!(shortcut(&ClientOp::FocusBlock("block:1".into())), None);
}

/// The palette's Lua rows, and the pick a Lua key opens: `lua/palette.png`
/// and `lua/pick.png` under `RUNE_SNAP_DIR`.
#[test]
fn lua_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    let mut rt = window(INIT);
    rt.update(|d, _| {
        d.toggle_palette();
        d.palette_query = rune::TextEdit::new("lua");
    });
    crate::test_support::drive::settle(&mut rt);
    crate::test_support::server::paint(gpu, &mut rt, GALLERY, SCALE, "lua", "palette");

    let mut rt = window(INIT);
    rt.key(ctrl_alt('g'));
    until(&mut rt, "the action's question", asking);
    crate::test_support::drive::settle(&mut rt);
    crate::test_support::server::paint(gpu, &mut rt, GALLERY, SCALE, "lua", "pick");
}
