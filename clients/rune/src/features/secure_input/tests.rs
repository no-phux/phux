use phux_protocol::ids::ResourceId;

use super::os::HELD;
use crate::desk::{Desk, Shown};
use crate::test_support::server::{bare_pane, session};

/// The process's secure-input count, as macOS would keep it.
fn count() -> i32 {
    HELD.with(std::cell::Cell::get)
}

/// A focused window showing pane 1, with pane 2 beside it; `prompt` says
/// whether pane 1 waits on a password.
fn window(prompt: bool) -> Desk {
    let mut desk = crate::test_support::window();
    let mut one = bare_pane(1, 1, "s");
    one.password = prompt;
    let two = bare_pane(2, 1, "s");
    desk.connection.topology = Some(crate::desk::topology(
        vec![session(1, "s", 1)],
        vec![one, two],
    ));
    desk.connection.shown = Some(Shown {
        resource: ResourceId::local(1),
        view: None,
    });
    desk.focused = true;
    desk
}

fn set_prompt(desk: &mut Desk, prompt: bool) {
    let topology = desk.connection.topology.as_mut().expect("topology");
    topology.panes[0].password = prompt;
}

#[test]
fn a_password_prompt_in_front_holds_secure_input_until_it_ends() {
    let before = count();
    let mut desk = window(false);
    assert!(!desk.sync_secure_input(), "a shell's line takes nothing");
    assert_eq!(count(), before);

    set_prompt(&mut desk, true);
    assert!(desk.sync_secure_input());
    assert_eq!(count(), before + 1);
    assert!(desk.secured(&ResourceId::local(1)), "the pane shows a lock");
    assert!(
        !desk.secured(&ResourceId::local(2)),
        "its neighbour doesn't"
    );
    assert!(!desk.sync_secure_input(), "held once, not once per poll");
    assert_eq!(count(), before + 1);

    set_prompt(&mut desk, false);
    assert!(desk.sync_secure_input());
    assert_eq!(count(), before, "the prompt ended");
    assert!(!desk.secured(&ResourceId::local(1)));
}

#[test]
fn leaving_the_window_or_the_pane_lets_go() {
    let before = count();
    let mut desk = window(true);
    desk.sync_secure_input();
    assert_eq!(count(), before + 1);
    desk.focused = false;
    desk.sync_secure_input();
    assert_eq!(count(), before, "another app is in front");
    desk.focused = true;
    desk.sync_secure_input();
    assert_eq!(count(), before + 1, "back again");

    desk.connection.shown = Some(Shown {
        resource: ResourceId::local(2),
        view: None,
    });
    desk.sync_secure_input();
    assert_eq!(count(), before, "keys go to another pane");

    desk.connection.shown = Some(Shown {
        resource: ResourceId::local(1),
        view: None,
    });
    desk.sync_secure_input();
    desk.connection
        .topology
        .as_mut()
        .expect("topology")
        .panes
        .remove(0);
    desk.sync_secure_input();
    assert_eq!(count(), before, "the pane closed mid-prompt");
}

#[test]
fn the_setting_turns_it_off_and_a_closed_window_lets_go() {
    let before = count();
    let mut desk = window(true);
    desk.sync_secure_input();
    assert_eq!(count(), before + 1);
    desk.toggle_secure_input();
    assert!(!desk.settings.mac.secure_input);
    assert_eq!(count(), before, "turned off");
    assert_eq!(desk.config_table().secure_input, Some(false));
    desk.toggle_secure_input();
    assert_eq!(count(), before + 1, "turned back on at the prompt");
    assert_eq!(
        desk.config_table().secure_input,
        None,
        "a default stays out"
    );
    drop(desk);
    assert_eq!(count(), before, "a closed window lets go");
}
