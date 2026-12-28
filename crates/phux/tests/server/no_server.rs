//! Another computer, on which no phux server runs. Only a person who goes
//! there starts one.

use std::error::Error;
use std::io::Read as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use crate::box_there::{Any, adds_up};
use crate::line::Computer;
use crate::server::{SOON, until};

type Tested = Result<(), Box<dyn Error>>;

const NONE: &str = "no phux server runs on 'box'";
/// What starts a server there.
const STARTS: &str = "--ensure";

#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn who_goes_there_starts_it_and_who_only_looks_does_not() -> Tested {
    for (verb, args) in [
        ("attach", &["box"][..]),
        ("new", &["--remote", "box", "-s", "work"]),
    ] {
        let (near, far) = (Any::start(2), Computer::new()?);
        near.knows("remote", &far.command(&[]));
        for looks in [
            &["ls", "box"][..],
            &["ls", "--remote", "box"],
            &["snapshot", "box/@1"],
        ] {
            let said = near.says(looks);
            assert!(said.err.contains(NONE), "{looks:?}: {said:?}");
        }
        assert!(!near.ran_there().contains(STARTS));

        let mut person = near.at_a_terminal(verb, args);
        adds_up(&mut person, "40+2", "42");
        assert!(person.painted().contains("started phux on box"), "{verb}");
        far.does(&["ls"])?;
        // It runs now, so nothing is started and nothing said.
        let mut person = near.at_a_terminal("attach", &["box"]);
        adds_up(&mut person, "50+5", "55");
        assert!(!person.painted().contains("started phux"));
        assert_eq!(near.ran_there().matches(STARTS).count(), 2, "{verb}");
    }
    Ok(())
}

/// Its programs are not gone: nothing of 2.0 was started there yet.
#[test]
fn a_computer_still_in_1x_is_named_so() -> Tested {
    let (near, far) = (Any::start(2), Computer::new()?);
    near.knows("remote", &far.command(&[]));
    let old = far.old();
    std::fs::create_dir_all(old.parent().ok_or("no folder")?)?;
    let _old = UnixListener::bind(old)?;
    let said = near.says(&["ls", "box"]);
    assert!(said.err.contains("but its 1.x one"), "{said:?}");
    Ok(())
}

/// The server here is the way to a linked one.
#[test]
fn no_server_here_is_not_taken_for_a_lost_computer() -> Tested {
    let here = Computer::new()?;
    let links = "[[satellites]]\nname = \"box\"\nendpoint = \"ssh://box\"\n";
    crate::person::configure(here.home.path(), links)?;
    let said = here.phux(&["ls", "--remote", "box"])?;
    assert!(said.err.contains("and none runs"), "{said:?}");
    Ok(())
}

/// To try again would not help, so a script has to read which of both it is.
#[test]
fn a_computer_that_was_never_added_is_told_from_one_that_is_away() -> Tested {
    let near = Any::start(2);
    near.knows("remote", &Computer::new()?.command(&[]));
    let away =
        "#!/bin/sh\necho 'ssh: connect to host box port 22: Connection refused' >&2\nexit 255\n";
    std::fs::write(near.home().join("ssh"), away)?;
    for (at, code) in [
        ("me@nowhere", "remote_unresolved"),
        ("box", "transport"),
        // It is the same one.
        ("me@box", "transport"),
    ] {
        let said = near.says(&["ls", "--remote", at, "--json"]);
        let read: serde_json::Value = serde_json::from_str(&said.err)?;
        assert_eq!(read["error"]["code"], code, "{said:?}");
        assert_eq!(said.code, Some(1), "{said:?}");
    }
    Ok(())
}

#[test]
fn a_script_reads_whether_it_was_started() -> Tested {
    let (near, far) = (Any::start(2), Computer::new()?);
    near.knows("remote", &far.command(&[]));
    for (name, started) in [("one", true), ("two", false)] {
        let made = near.does(&["new", "--json", "--remote", "box", "-s", name]);
        let made: serde_json::Value = serde_json::from_str(&made)?;
        assert_eq!(made["session"], name, "{made}");
        assert_eq!(made["started_server"] == true, started, "{made}");
    }
    Ok(())
}

#[test]
fn nothing_is_started_on_a_linked_computer() -> Tested {
    let (near, far) = (Any::start(2), Computer::new()?);
    near.knows("satellites", &far.command(&[]));
    near.at_a_terminal("attach", &["box"])
        .await_painted(&[NONE], SOON);
    assert!(!near.ran_there().contains(STARTS));
    Ok(())
}

/// Somebody may have ended it on purpose.
#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn a_client_that_loses_the_server_does_not_start_it_again() -> Tested {
    let (near, far) = (Any::start(2), Computer::new()?);
    let mut server = far.starts(&["--session", "work"])?;
    near.knows("remote", &far.command(&[]));
    let mut person = near.at_a_terminal("attach", &["box"]);
    person.send(b"clear; echo is-$((40+2))\r");
    person.await_painted(&["is-42"], SOON);
    let before = near.ran_there().lines().count();
    server.kill()?;
    server.wait()?;
    until("it looks for the server again", || {
        (near.ran_there().lines().count() >= before + 2).then_some(())
    });
    assert!(!near.ran_there().contains(STARTS));
    assert!(UnixStream::connect(far.socket()).is_err());
    Ok(())
}

#[test]
fn a_computer_nobody_added_is_not_set_up_without_a_word() {
    let near = Any::start(2);
    let said = near.says(&["ls", "--remote", "nobox"]);
    assert!(said.err.contains("phux host add nobox"), "{said:?}");
    let mut person = near.at_a_terminal("attach", &["--remote", "nobox"]);
    person.await_painted(&["over ssh, and pair with it? [y/N]"], SOON);
    person.send(b"n\r");
    person.await_painted(&["phux host add nobox"], SOON);
    assert_eq!(near.ran_there(), "");
}

/// The desktop app calls so by itself, and otherwise when a person opens the
/// computer.
#[test]
fn an_app_says_whether_a_person_goes_there() -> Tested {
    let (near, far) = (Any::start(2), Computer::new()?);
    near.knows("remote", &far.command(&[]));
    let door = near.home().join("door");
    let listener = UnixListener::bind(&door)?;
    let door = door.to_str().ok_or("no door")?;
    let mut pipe = near.command(&["host-pipe", "--", "box", door]).spawn()?;
    let mut said = String::new();
    listener.accept()?.0.read_to_string(&mut said)?;
    assert_eq!(said.trim(), format!("lost {NONE}"));
    pipe.wait()?;
    assert!(!near.ran_there().contains(STARTS));

    let mut pipe = near
        .command(&["host-pipe", "--start", "--", "box", door])
        .spawn()?;
    let (way, _) = listener.accept()?;
    until("a server there", || UnixStream::connect(far.socket()).ok());
    drop(way);
    pipe.wait()?;
    Ok(())
}

/// What an agent's hook waits for keeps a person waiting.
#[test]
fn a_server_that_hangs_costs_no_more_than_was_allowed() -> Tested {
    let dir = tempfile::tempdir()?;
    let socket = dir.path().join("phux2.sock");
    // It takes the connection and says nothing.
    let _hangs = UnixListener::bind(&socket)?;
    let near = Any::start(2);
    for verb in [
        &["status", "--json"][..],
        &["agent", "show", "--json", "@1"],
    ] {
        let mut asks = near.command(verb);
        asks.env("PHUX_SOCKET", &socket).env("PHUX_TIMEOUT", "0.2");
        let started = Instant::now();
        assert_eq!(asks.output()?.status.code(), Some(4), "{verb:?}");
        // Without it, a server has 10 s.
        let took = started.elapsed();
        assert!(took < Duration::from_secs(4), "{verb:?} took {took:?}");
    }
    Ok(())
}

/// It would wait for ever for what nobody tells.
#[test]
fn a_script_that_listens_says_that_no_server_runs() -> Tested {
    let here = Computer::new()?;
    let script = "rex.on('block_closed', print)";
    let said = here.command(&["lua", "do", "-e", script]).output()?;
    let err = String::from_utf8(said.stderr)?;
    assert_eq!(said.status.code(), Some(1), "{err}");
    assert!(err.contains("no phux server"), "{err}");
    Ok(())
}
