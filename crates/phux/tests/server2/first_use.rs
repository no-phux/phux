//! What a person meets first: `phux` alone, what it says when something is
//! wrong, and where to read more.

use std::error::Error;

use portable_pty::CommandBuilder;

use crate::desk::{Desk, cells};
use crate::line::Computer;
use crate::person::configure;
use crate::server::until;

type Tested = Result<(), Box<dyn Error>>;

/// `phux` alone, at a terminal there.
fn alone(here: &Computer) -> Desk {
    let typed = here.command(&[]);
    let mut command = CommandBuilder::new(typed.get_program());
    command.env_clear();
    for (name, value) in typed.get_envs() {
        if let Some(value) = value {
            command.env(name, value);
        }
    }
    command.env("TERM", "xterm-256color");
    command.cwd(here.home.path());
    Desk::of(command, cells(100, 24))
}

fn leaves(desk: &mut Desk) {
    desk.types(b"\x01d");
    let status = until("it ends", || desk.child.try_wait().unwrap());
    assert!(status.success(), "{status:?}");
    assert!(desk.is_cooked());
}

#[test]
fn the_first_command_starts_it_and_the_next_comes_back() -> Tested {
    let here = Computer::new()?;
    let mut desk = alone(&here);
    desk.types(b"echo \"<$((40+2))>\"\r");
    desk.shows("<42>");
    leaves(&mut desk);
    let mut desk = alone(&here);
    desk.shows("<42>");
    leaves(&mut desk);
    assert_eq!(here.blocks()?.len(), 1);
    Ok(())
}

/// It is ignored alone, and takes no other key with it.
#[test]
fn a_key_that_is_none_leaves_the_others() -> Tested {
    let here = Computer::new()?;
    let keys = "[defaults]\nshell = \"/bin/sh\"\n\
                [keybindings.prefix-table]\n\"q-\" = \"kill-pane\"\nd = \"detach\"\n";
    configure(here.home.path(), keys)?;
    let mut desk = alone(&here);
    desk.types(b"echo \"<$((40+2))>\"\r");
    desk.shows("<42>");
    leaves(&mut desk);
    Ok(())
}

#[test]
fn a_server_that_can_not_read_the_config_says_what_to_do() -> Tested {
    let here = Computer::new()?;
    configure(here.home.path(), "[defaults\n")?;
    let said = here.phux(&["server"])?;
    assert_ne!(said.code, Some(0), "{said:?}");
    for told in [
        "cannot start",
        ".config/phux/config.toml",
        "phux config check",
    ] {
        assert!(said.err.contains(told), "{told}: {said:?}");
    }
    assert!(!here.socket().exists());
    Ok(())
}

#[test]
fn it_says_where_its_log_and_its_socket_are() -> Tested {
    let here = Computer::new()?;
    here.does(&["new", "--json", "-s", "work"])?;
    let log = here.home.path().join("state/phux-dev/server.log");
    assert!(log.exists());
    let log = log.display().to_string();
    let socket = here.socket().display().to_string();
    for (args, told) in [
        (&["status"][..], &[&log, &socket][..]),
        (&["logs"], &[&log]),
        (&["doctor"], &[&log, &socket]),
    ] {
        let said = here.phux(args)?;
        for told in told {
            assert!(
                said.out.contains(*told),
                "{args:?} without {told}: {said:?}"
            );
        }
    }
    Ok(())
}

/// Nobody has to have started it to ask, or to have it ended.
#[test]
fn that_none_runs_is_an_answer() -> Tested {
    let here = Computer::new()?;
    let said = here.phux(&["status", "--json"])?;
    assert_eq!(said.code, Some(1), "{said:?}");
    let status: serde_json::Value = serde_json::from_str(&said.out)?;
    assert_eq!(status["running"], false);
    assert_eq!(status["error"]["code"], "no_server");
    here.does(&["kill", "--server"])?;
    // A name that is none starts none either.
    let said = here.phux(&["new", "--json", "-s", "a:b"])?;
    assert_eq!(said.refusal().0, "invalid_session_name");
    assert!(!here.socket().exists());
    Ok(())
}
