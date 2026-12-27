//! What a script relies on: keys, rows on a pipe, answers when something is
//! not there, and what a program finds around it.

use std::error::Error;
use std::io::Write as _;
use std::process::Stdio;

use serde_json::Value;

use crate::cli::{phux, phux_at, phux_command, shows, with};
use crate::person::configure;
use crate::server::{Server, built, until};

type Tested = Result<(), Box<dyn Error>>;

#[test]
fn every_named_key_arrives_as_that_key() {
    let server = Server::new();
    let at = with(&server, "keys", &["cat", "-v"]);
    let keys = "[ F1 PageUp PPage NPage Delete DC IC BTab C-Space ] Enter";
    let keys: Vec<_> = keys.split(' ').collect();
    phux(&server, &[&["send-keys", &at][..], &keys].concat()).ok();
    shows(&server, &at, "[^[OP^[[5~^[[5~^[[6~^[[3~^[[3~^[[2~^[[Z^@]");
}

/// Keys before the wrong one are not sent either.
#[test]
fn a_mistyped_key_sends_nothing() {
    let server = Server::new();
    let at = with(&server, "keys", &["cat"]);
    let said = phux(&server, &["send-keys", &at, "before", "PageUpp", "Enter"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("`PageUp`"), "{said:?}");
    phux(&server, &["send-keys", &at, "after", "Enter"]).ok();
    shows(&server, &at, "after\nafter");
    let shown = phux(&server, &["snapshot", &at]).out;
    assert!(!shown.contains("before"), "{shown}");
}

/// The newline that `echo` ends with is no second Enter.
#[test]
fn a_line_on_a_pipe_is_submitted_once() -> Tested {
    let server = Server::new();
    let reads = "while IFS= read -r line; do echo \"got[$line]\"; done";
    let at = with(&server, "reads", &["sh", "-c", reads]);
    let mut sends = phux_command(server.home.path(), &server.socket())
        .args(["send", "--submit", &at])
        .stdin(Stdio::piped())
        .spawn()?;
    let mut input = sends.stdin.take().ok_or("a pipe")?;
    input.write_all(b"ship it\r\n")?;
    drop(input);
    assert!(sends.wait()?.success());
    phux(&server, &["send-keys", &at, "over", "Enter"]).ok();
    shows(&server, &at, "got[over]");
    let shown = phux(&server, &["snapshot", &at]).out;
    let got: Vec<_> = shown
        .lines()
        .filter(|line| line.starts_with("got["))
        .collect();
    assert_eq!(got, ["got[ship it]", "got[over]"]);
    Ok(())
}

#[test]
fn a_screen_on_a_pipe_is_its_rows_alone() {
    let server = Server::new();
    let says = "printf 'one\\ntwo\\nthree'; exec sleep 600";
    let at = with(&server, "rows", &["sh", "-c", says]);
    shows(&server, &at, "three");
    let shown = |flags: &[&str]| phux(&server, &[&["snapshot", &at], flags].concat()).out;
    assert_eq!(shown(&[]).trim_end(), "one\ntwo\nthree");
    assert_eq!(shown(&["--to-cursor"]).trim_end(), "one\ntwo\nthree");
    let last = shown(&["--to-cursor", "--tail", "2"]);
    assert_eq!(last.trim_end(), "two\nthree");
}

#[test]
fn every_verb_says_alike_that_something_is_not_there() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    for verb in [
        &["agent", "show", "--json", "nosuch"][..],
        &["kill", "--json", "--yes", "@999"],
        &["kill", "--json", "--yes", "nosuch"],
        &["lock", "--json", "nosuch:x"],
        &["ls", "--json", "nosuch"],
        &["mv", "--json", "@999", "work"],
        &["paste", "--json", "nosuch", "x"],
        &["relaunch", "--json", "nosuch"],
        &["rename", "--json", "nosuch", "other"],
        &["resize", "--json", "nosuch", "80x24"],
        &["restore", "--json", "nosuch"],
        &["rm", "--json", "--yes", "nosuch"],
        &["run", "--json", "nosuch", "true"],
        &["send-keys", "--json", "nosuch", "x"],
        &["snapshot", "--json", "nosuch"],
        &["tag", "add", "--json", "nosuch", "ci"],
        &["unlock", "--json", "nosuch:x"],
        &["wait", "--json", "--until", "x", "nosuch"],
    ] {
        let said = phux(&server, verb);
        assert_eq!(said.code, Some(1), "{verb:?}: {said:?}");
        assert_eq!(said.refusal().0, "no_such_target", "{verb:?}");
    }
    phux(&server, &["snapshot", "work"]).ok();
}

#[test]
fn a_program_finds_which_terminal_it_is_in() {
    let server = Server::new();
    let says = "echo $TERM $COLORTERM $TERM_PROGRAM; echo at:$PHUX_SOCKET; exec sleep 600";
    let at = with(&server, "around", &["sh", "-c", says]);
    shows(&server, &at, "xterm-256color truecolor phux");
    let rows = phux(&server, &["snapshot", &at]).out.replace('\n', "");
    let socket = server.socket();
    assert!(rows.contains(&format!("at:{}", socket.display())), "{rows}");
}

/// An agent opens its helpers beside itself, wherever others look.
#[test]
fn what_a_pane_opens_is_in_its_session_and_directory() -> Tested {
    let server = Server::new();
    let there = server.home.path().join("there");
    std::fs::create_dir(&there)?;
    let there = there.canonicalize()?;
    let there = there.to_str().ok_or("a path")?;
    let made = ["new", "--json", "-s", "one", "-c", there, "--", "/bin/sh"];
    let one = format!("@{}", phux(&server, &made).json()["terminal_id"]);
    with(&server, "two", &["cat"]);
    let opens = format!("{} spawn -- cat", built("phux").display());
    phux(&server, &["send-keys", &one, &opens, "Enter"]).ok();
    until("two of them, both there", || {
        let listed = phux(&server, &["ls", "--json", "one"]).json();
        let blocks = listed["blocks"].as_array()?;
        let are_there = blocks.iter().all(|block| block["directory"] == there);
        (blocks.len() == 2 && are_there).then_some(())
    });
    Ok(())
}

/// A person repairs the file with the terminals that are open.
#[test]
fn a_broken_configuration_ends_nothing() -> Tested {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    configure(server.home.path(), "this is not = = toml\n")?;
    let said = phux(&server, &["config", "reload"]);
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("config.toml: 1:6"), "{said:?}");
    phux(&server, &["send-keys", &at, "still", "Enter"]).ok();
    shows(&server, &at, "still\nstill");
    Ok(())
}

#[test]
fn a_script_is_told_what_to_do_about_a_refusal() -> Tested {
    let server = Server::new();
    let missed = phux(&server, &["snapshot", "--json", "nosuch"]);
    let none = server.home.path().join("none/phux2.sock");
    let no_server = phux_at(server.home.path(), &none, &["ls", "--json"]);
    for said in [missed, no_server] {
        let error: Value = serde_json::from_str(said.err.trim())?;
        assert_ne!(error["remedy"], "", "{error}");
    }
    Ok(())
}

/// A name that would be read as something else names nothing.
#[test]
fn a_session_gets_no_name_that_can_not_be_said() {
    let server = Server::new();
    phux(&server, &["new", "--json", "-s", "work", "--", "cat"]).ok();
    for name in ["a:b", "@7", "#x"] {
        let said = phux(&server, &["new", "--json", "-s", name, "--", "cat"]);
        assert_eq!(said.code, Some(2), "{name}: {said:?}");
        assert_eq!(said.refusal().0, "invalid_session_name", "{name}");
        let said = phux(&server, &["rename", "--json", "work", name]);
        assert_eq!(said.refusal().0, "invalid_session_name", "{name}");
    }
}

/// A script sets how long it waits, and is told what to do next.
#[test]
fn a_silent_server_is_waited_for_as_long_as_was_said() -> Tested {
    let home = tempfile::tempdir()?;
    let socket = home.path().join("phux2.sock");
    let _silent = std::os::unix::net::UnixListener::bind(&socket)?;
    let ls = |within: &str| {
        let mut ls = phux_command(home.path(), &socket);
        ls.args(["ls", "--json"])
            .env("PHUX_TIMEOUT", within)
            .output()
    };
    let said = ls("0.2")?;
    assert_eq!(said.status.code(), Some(4), "{said:?}");
    let error: Value = serde_json::from_slice(&said.stderr)?;
    assert_eq!(error["error"]["code"], "timeout");
    let message = error["error"]["message"].as_str().ok_or("a message")?;
    assert!(message.contains("0.2"), "{message}");
    assert_ne!(error["remedy"], "", "{error}");
    let said = ls("abc")?;
    assert_eq!(said.status.code(), Some(2), "{said:?}");
    Ok(())
}
