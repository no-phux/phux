//! The phux at one end of ssh is a released 1.x, its own program, and the other one is this.

use super::*;

/// The released program goes to `far` over ssh, which only a terminal does.
fn released_attaches(near: &Any, far: &Any) -> PtyAttach {
    near.adds(far);
    PtyAttach::start_client(
        "attach",
        &["--ssh", "box", "work"],
        (100, 24),
        |_, command| {
            command.get_argv_mut()[0] = phux_old_server::program().unwrap().into();
            for (key, value) in command_env(near.home(), &near.home().join("none.sock")) {
                command.env(key, value);
            }
            command.env("XDG_CONFIG_HOME", near.home().join(".config"));
            command.cwd(near.home());
        },
    )
}

/// It works as long as the 1.x server there still runs, whose phux was updated meanwhile.
#[test]
fn a_1x_here_reaches_the_1x_server_of_a_computer_that_was_updated() {
    let near = Any::start(2);
    let far = Any::start(1);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/sh"]);
    let mut person = released_attaches(&near, &far);
    // It drops what was typed before its screen was there.
    person.await_painted(&["Your session is live"], SOON);
    adds_up(&mut person, "40+2", "42");
    assert!(near.ran_there().contains("stdio-bridge"));
}

/// What the 2.0 server there answers gets through.
#[test]
fn a_1x_here_hears_why_a_2_0_server_there_refuses_it() {
    let near = Any::start(2);
    let far = Any::start(2);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let person = released_attaches(&near, &far);
    person.await_painted(&["client offered 1.0.0, server requires 2.x"], SOON);
    assert!(near.ran_there().contains("stdio-bridge"));
}

/// Its own `phux stdio-bridge` is at the other end.
#[test]
fn a_computer_with_the_released_1x_is_to_be_updated() {
    let near = Any::start(2);
    let far = Any::start(1);
    let program = phux_old_server::program().unwrap();
    let mut there = far.command(&[]);
    let first = format!("{}:/usr/bin:/bin", program.parent().unwrap().display());
    there.env("PATH", first);
    near.knows("remote", &there);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    refuses_all(&near);
    assert!(near.ran_there().contains("stdio-bridge"));
    assert!(far.does(&["ls"]).contains("work"));
}
