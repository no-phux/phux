//! `phux attach` is given a pane, a tab or a link, and begins there.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;

use crate::box_there::{Any, adds_up};
use crate::server::SOON;
use crate::verbs::tab;

/// A session `work` with @1 in the tab `first` and @2 in the tab `logs`, and
/// @3 in `play`.
fn fills(one: &Any) -> Result<(), Box<dyn Error>> {
    one.does(&["new", "--json", "-s", "work", "--", "/bin/sh"]);
    one.does(&["spawn", "--json", "--session", "work", "--", "/bin/sh"]);
    one.does(&["new", "--json", "-s", "play", "--", "/bin/sh"]);
    let said: serde_json::Value = serde_json::from_str(&one.does(&["ls", "--json", "work"]))?;
    let blocks = said["blocks"].as_array().ok_or("no blocks")?;
    for (at, name) in [("@1", "first"), ("@2", "logs")] {
        let key = tab(blocks, at);
        let key = key.as_str().ok_or("no tab")?;
        one.does(&["rename", &format!("^{key}"), name]);
    }
    Ok(())
}

/// In place of the client: it keeps what it is told.
#[test]
fn the_client_is_told_which_pane_or_tab() -> Result<(), Box<dyn Error>> {
    let (near, far) = (Any::start(2), Any::start(2));
    near.adds(&far);
    fills(&near)?;
    fills(&far)?;
    let (client, told) = (near.home().join("client"), near.home().join("told"));
    std::fs::write(
        &client,
        format!("#!/bin/sh\necho \"$*\" > '{}'\n", told.display()),
    )?;
    std::fs::set_permissions(&client, std::fs::Permissions::from_mode(0o700))?;
    let env = [("PHUX_BLOOD_TUI", &client)];
    for (target, begins) in [
        ("work", "--name work --"),
        ("@2", "--name work --pane @2 "),
        ("@3", "--name play --pane @3 "),
        ("work:first", "--name work --tab 0 "),
        ("work:logs", "--name work --tab 1 "),
        ("phux://pane/@2", "--name work --pane @2 "),
        ("phux://session/play", "--name play --"),
        ("box/@2", "--name work --pane @2 "),
        ("box/work:logs", "--name work --tab 1 "),
    ] {
        let mut person = near.at_a_terminal_with(&env, "attach", &[target]);
        let ended = person.wait_exit(SOON);
        assert!(ended.success(), "{target}: {}", person.painted());
        let said = std::fs::read_to_string(&told)?;
        assert!(said.contains(begins), "{target}: {said}");
        let is_alone = begins.ends_with("--");
        let is_told = said.contains("--pane") || said.contains("--tab");
        assert_ne!(is_alone, is_told, "{target}: {said}");
        std::fs::remove_file(&told)?;
    }
    for (target, why) in [
        ("@99", "@99"),
        ("work:nothing", "there is no tab"),
        ("work:1", "use the tab's name"),
        ("nothing", "no session or computer called `nothing`"),
    ] {
        near.at_a_terminal_with(&env, "attach", &[target])
            .await_painted(&[why], SOON);
        assert!(!told.exists(), "{target}");
    }
    Ok(())
}

/// The client can't begin there, and in another pane nobody would expect the keyboard.
#[test]
fn a_tile_of_another_computer_is_refused() {
    let (near, far) = (Any::start(2), Any::start(2));
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    near.does(&["new", "--json", "-s", "here", "--", "/bin/cat"]);
    near.does(&["insert-pane", "@1", "box/@1"]);
    let mut person = near.at_a_terminal("attach", &["@2"]);
    person.await_painted(&["runs on another computer", "phux attach here"], SOON);
    assert!(!person.wait_exit(SOON).success());
}

#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn the_keyboard_is_in_the_pane_or_tab_that_was_named() -> Result<(), Box<dyn Error>> {
    let here = Any::start(2);
    fills(&here)?;
    for (target, at, sum, is) in [
        ("@1", "@1", "40+2", "42"),
        ("@2", "@2", "50+5", "55"),
        ("work:first", "@1", "60+6", "66"),
        ("work:logs", "@2", "70+7", "77"),
    ] {
        adds_up(&mut here.at_a_terminal("attach", &[target]), sum, is);
        assert!(here.does(&["snapshot", at]).contains(is), "{target}");
    }
    Ok(())
}
