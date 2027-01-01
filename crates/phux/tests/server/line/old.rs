//! A 1.x server that still runs, which this phux leaves alone and hands
//! whoever names it over to.

use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::process::Stdio;

use serde_json::json;

use super::{Computer, Tested};
use crate::mcp::Mcp;
use crate::server::{SOON, until};
#[cfg(target_os = "linux")]
use crate::server::{built, serving};

/// Its programs go on, the person hears of them, and only the person ends
/// them.
#[test]
fn a_1x_server_is_left_alone_and_named() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    let counts = "i=0; while :; do i=$((i+1)); echo $i > count; sleep 0.05; done";
    here.starts_1x()?;
    here.does(&["--socket", old, "new", "--json", "-s", "old"])?;
    here.does(&["--socket", old, "send-keys", "old", counts, "Enter"])?;
    let count = || -> Option<u32> {
        let text = std::fs::read_to_string(here.home.path().join("count"));
        text.ok()?.trim().parse().ok()
    };
    let first = until("it counts", count);

    // Before there is one of 2.0 they are not to think that all is gone.
    let said = here.phux(&["ls"])?;
    assert_eq!(said.code, Some(1), "{said:?}");
    assert!(said.err.contains("1 pane in 1 session"), "{said:?}");
    assert!(said.err.contains(&format!("phux --socket {old} ls")));
    let upgrade = here.phux(&["upgrade"])?;
    assert_eq!(upgrade.code, Some(1), "{upgrade:?}");
    assert!(
        upgrade.err.contains("a phux 1.x server still runs here"),
        "{upgrade:?}"
    );
    let said = here.phux(&["update", "--after"])?;
    assert!(said.out.contains("1 pane in 1 session"), "{said:?}");
    assert!(said.out.contains(&format!("phux --socket {old} attach")));
    assert!(
        said.out
            .contains("phux update --channel stable --version v0.194.0"),
        "{said:?}"
    );

    here.does(&["server", "--ensure"])?;
    let said = here.phux(&["update", "--after"])?.out;
    assert!(said.contains("the 2.0 server that you have"), "{said}");
    assert!(!said.contains("Only in phux 1.x"), "it has it all: {said}");
    let said = here.phux(&["ls"])?;
    assert!(
        said.err.contains("1.x") && said.err.contains("1 pane in 1 session"),
        "{said:?}"
    );
    assert!(
        said.err
            .contains(&format!("phux --socket {old} server stop"))
    );
    let said = here.phux(&["status"])?.out;
    assert!(said.contains("Sessions:  1\n"), "{said}");
    let listed = here.phux(&["status", "--json"])?.json();
    assert_eq!(listed["old_server"]["socket"], old);
    assert_eq!(listed["old_server"]["panes"], 1);
    here.stops()?;
    here.does(&["server", "--ensure"])?;
    until("it still counts", || count().filter(|now| *now > first + 5));

    here.does(&["--socket", old, "server", "stop", "--yes"])?;
    let listed = here.phux(&["status", "--json"])?.json();
    assert!(listed["old_server"].is_null(), "{listed}");
    assert!(here.phux(&["ls"])?.err.is_empty());
    Ok(())
}

/// An update puts another file in the place of the one that it runs.
#[test]
#[cfg(target_os = "linux")]
fn a_1x_server_is_reached_after_two_updates() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    let bin = here.home.path().join("bin");
    std::fs::create_dir(&bin)?;
    let installed = bin.join("phux");
    std::fs::copy(phux_old_server::program().unwrap(), &installed)?;
    let mut starts = here.runs_1x(&installed, &["server", "--ensure", "--no-seed"]);
    assert!(starts.status()?.success());
    let tools = crate::runner::manifest_dir().join("../../packaging/phux-mcp");
    std::fs::copy(tools, bin.join("phux-mcp"))?;
    for _ in 0..2 {
        let next = bin.join("next");
        std::fs::copy(built("phux"), &next)?;
        std::fs::rename(&next, &installed)?;
    }
    here.does(&["--socket", old, "new", "--json", "-s", "work"])?;
    // From a pane of the 2.0 server, whose number a pane of the old one has too.
    here.does(&["server", "--ensure"])?;
    let new = here.socket();
    let pane = [
        ("PHUX_SOCKET", old),
        ("PHUX_TERMINAL_SERVER", new.to_str().ok_or("no text")?),
        ("PHUX_TERMINAL_ID", "1"),
    ];
    let mut lists = here.at_a_terminal_with(&pane, "ls", &[]);
    lists.await_painted(&["work"], SOON);
    assert!(lists.wait_exit(SOON).success(), "{}", lists.painted());
    let painted = lists.painted();
    // It would warn of a variable that it does not know.
    assert!(!painted.contains("PHUX_TERMINAL_SERVER"), "{painted}");
    let mut person = here.at_a_terminal_with(&pane, "attach", &["--socket", old, "work"]);
    person.await_painted(&["work"], SOON);
    person.send(b"echo is-$((40+2))\r");
    person.await_painted(&["is-42"], SOON);
    person.send(b"\x01d");
    assert!(person.wait_exit(SOON).success(), "{}", person.painted());
    // By words that only 1.x knows, wherever the socket stands.
    for args in [
        ["--socket", old, "perf", "--json"],
        ["perf", "--json", "--socket", old],
    ] {
        let said = here.phux(&args)?;
        assert!(said.json()["process"].is_object(), "{said:?}");
    }
    // This program was two files, and the other one is gone.
    for program in ["phux", "phux-mcp"] {
        let mut tools = here.runs_1x(&bin.join(program), &[][..]);
        if program == "phux" {
            tools.arg("mcp");
        }
        let said = tools.output()?;
        let why = String::from_utf8_lossy(&said.stderr);
        assert_eq!(said.status.code(), Some(1), "{program}: {why}");
        assert!(why.contains("went with the update"), "{program}: {why}");
    }
    let said = here.phux(&["--socket", old, "server", "stop", "--yes", "--json"])?;
    assert_eq!(said.code, Some(0), "{said:?}");
    assert!(UnixStream::connect(old).is_err());
    here.stops()
}

/// What stays with this phux does so when it can't be read, and no released 1.x
/// is told anything on standard input.
#[test]
fn some_words_are_not_handed_to_a_1x_server() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    here.starts_1x()?;
    for args in [&["host", "add", "box", "--of-1x"][..], &["plugin", "of-1x"]] {
        let said = here.phux(&[&["--socket", old], args].concat())?;
        assert_eq!(said.code, Some(2), "{said:?}");
        assert!(!said.err.contains("1.x server"), "{said:?}");
    }
    let mut asks = here.command(&[phux_mcp::words::ON_STDIN]);
    let mut asks = asks
        .env("PHUX_SOCKET", old)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    asks.stdin
        .take()
        .ok_or("no input")?
        .write_all(b"[\"ls\"]\n")?;
    let said = asks.wait_with_output()?;
    let why = String::from_utf8_lossy(&said.stderr);
    assert_eq!(said.status.code(), Some(1), "{why}");
    assert!(why.contains("these tools do not reach it"), "{why}");
    here.does(&["--socket", old, "server", "stop", "--yes"])
}

/// Its release is still there whole, as its tools are a program of their own.
#[test]
fn the_tools_in_a_pane_of_a_1x_server_are_its_own() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    here.starts_1x()?;
    let at = old.to_str().ok_or("no text")?;
    here.does(&["--socket", at, "new", "--json", "-s", "work"])?;
    let mut tools = Mcp::at(here.home.path(), &old);
    let listed = tools.does("phux_ls", &json!({}));
    assert_eq!(listed["sessions"][0]["windows"], 1, "{listed}");
    tools.does(
        "phux_paste",
        &json!({ "target": "work", "text": "two\nlines" }),
    );
    drop(tools);
    here.does(&["--socket", at, "server", "stop", "--yes"])
}

/// Who sits in a pane of it is told so, as before.
#[test]
fn a_pane_of_a_1x_server_is_still_known_as_one() -> Tested {
    let here = Computer::new()?;
    let old = here.old();
    let old = old.to_str().ok_or("no text")?;
    here.starts_1x()?;
    here.does(&["--socket", old, "new", "--json", "-s", "work"])?;
    let pane = [("PHUX_SOCKET", old), ("PHUX_TERMINAL_ID", "1")];
    let mut person = here.at_a_terminal_with(&pane, "attach", &["work"]);
    person.await_painted(&["one of this server's own panes"], SOON);
    assert!(!person.wait_exit(SOON).success());
    here.does(&["--socket", old, "server", "stop", "--yes"])
}

/// Else it would start itself without end.
#[test]
#[cfg(target_os = "linux")]
fn a_program_that_is_none_of_1x_after_all_says_so() -> Tested {
    let here = Computer::new()?;
    let (old, two) = (here.old(), here.socket());
    let copy = here.home.path().join("phux");
    std::fs::copy(crate::server::serving(), &copy)?;
    let two = two.to_str().ok_or("no text")?;
    let mut starts = here.runs_1x(&copy, &["--socket", two, "server", "--ensure"]);
    assert!(starts.status()?.success());
    // A link by path would be followed to its name.
    std::fs::hard_link(two, &old)?;
    let old = old.to_str().ok_or("no text")?;
    for args in [&["ls"][..], &["server", "stop", "--yes"]] {
        let said = here.phux(&[&["--socket", old], args].concat())?;
        assert_eq!(said.code, Some(1), "{said:?}");
        assert!(said.err.contains("is not phux 1.x"), "{said:?}");
    }
    std::fs::remove_file(old)?;
    here.stops()
}

/// Only the two usual names say what is there. Any other is asked.
#[test]
fn a_socket_has_whatever_name_a_person_gives_it() -> Tested {
    let here = Computer::new()?;
    let own = here.own();
    let own = own.to_str().ok_or("no text")?;
    let at = |args: &[&str]| here.phux(&[&["--socket", own], args].concat());
    let does = |args: &[&str]| -> Tested {
        let said = at(args)?;
        assert_eq!(said.code, Some(0), "{args:?}: {said:?}");
        Ok(())
    };
    does(&["server", "--ensure"])?;
    does(&["new", "--json", "-s", "work"])?;
    let listed = at(&["ls", "--json"])?;
    assert!(super::named(&listed.json(), "work"), "{listed:?}");
    does(&["upgrade"])?;
    does(&["send-keys", "work", "echo is-$((40+2))", "Enter"])?;
    until("it goes on", || {
        let shown = at(&["snapshot", "work"]).ok()?;
        shown.out.contains("is-42").then_some(())
    });
    does(&["server", "stop", "--yes"])?;
    assert!(UnixStream::connect(own).is_err());
    // A verb that needs one starts it there.
    does(&["new", "--json", "-s", "more"])?;
    let listed = at(&["ls", "--json"])?;
    assert!(super::named(&listed.json(), "work"), "{listed:?}");
    does(&["server", "stop", "--yes"])
}

/// A build that takes such a name for that of a 1.x server would end everything
/// there, so it is refused.
#[test]
#[cfg(target_os = "linux")]
fn a_build_that_does_not_serve_that_name_takes_no_place_there() -> Tested {
    use std::os::unix::fs::PermissionsExt as _;

    let here = Computer::new()?;
    let (own, installed) = (here.own(), here.home.path().join("target/phux"));
    std::fs::create_dir(here.home.path().join("target"))?;
    let own = own.to_str().ok_or("no text")?;
    std::fs::copy(serving(), &installed)?;
    let mut starts = here.runs_1x(&installed, &["--socket", own, "server", "--ensure"]);
    assert!(starts.status()?.success());
    here.does(&["--socket", own, "new", "--json", "-s", "work", "--", "cat"])?;

    let older = format!(
        "#!/bin/sh\nphux='{}'\n[ -n \"$PHUX_PROBE_UPGRADE_BLOB\" ] || exec \"$phux\" \"$@\"\n\
         says=$(\"$phux\" \"$@\") || exit 1\necho \"$says\" | grep -v any-socket-name\n",
        serving().display()
    );
    let new = installed.with_extension("new");
    std::fs::write(&new, older)?;
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(new, &installed)?;
    let said = here.phux(&["--socket", own, "upgrade"])?;
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("serves no socket but"), "{said:?}");
    here.does(&["--socket", own, "send-keys", "work", "goes-on", "Enter"])?;
    until("it goes on", || {
        let shown = here.phux(&["--socket", own, "snapshot", "work"]).ok()?;
        shown.out.contains("goes-on\ngoes-on").then_some(())
    });
    Ok(())
}

/// A 1.x server there is known by its answer, and none of 2.0 starts in its
/// place or in the usual one of 1.x.
#[test]
fn a_1x_server_of_another_name_is_handed_over_to() -> Tested {
    let here = Computer::new()?;
    let (own, old) = (here.own(), here.old());
    let own = own.to_str().ok_or("no text")?;
    let old = old.to_str().ok_or("no text")?;
    let starts = ["--socket", own, "server", "--ensure", "--no-seed"];
    let started = here.in_1x(&starts).output()?;
    assert!(started.status.success(), "{started:?}");
    here.does(&["--socket", own, "new", "--json", "-s", "work"])?;
    // Words that only 1.x knows.
    let said = here.phux(&["--socket", own, "perf", "--json"])?;
    assert!(said.json()["process"].is_object(), "{said:?}");
    let said = here.phux(&["--socket", own, "server", "--ensure"])?;
    assert_ne!(said.code, Some(0), "{said:?}");
    assert!(said.err.contains("is not phux 2.0"), "{said:?}");
    here.does(&["--socket", own, "server", "stop", "--yes"])?;
    let said = here.phux(&["--socket", old, "server", "--ensure"])?;
    assert_ne!(said.code, Some(0), "{said:?}");
    assert!(said.err.contains("phux 1.x"), "{said:?}");
    assert!(!here.old().exists());
    Ok(())
}

/// Each has a store of its own, and what is said of one is not of another.
#[test]
fn a_1x_server_beside_one_with_a_socket_of_its_own_is_counted_by_its_store() -> Tested {
    let here = Computer::new()?;
    let (own, old) = (here.own(), here.old());
    let beside = own.with_file_name("phux.sock");
    let own = own.to_str().ok_or("no text")?;
    let old = old.to_str().ok_or("no text")?;
    let beside = beside.to_str().ok_or("no text")?;
    here.starts_1x()?;
    for name in ["one", "two"] {
        here.does(&["--socket", old, "new", "--json", "-s", name])?;
    }
    let starts = ["--socket", beside, "server", "--ensure", "--no-seed"];
    let started = here.in_1x(&starts).output()?;
    assert!(started.status.success(), "{started:?}");
    here.does(&["--socket", beside, "new", "--json", "-s", "three"])?;

    here.does(&["--socket", own, "server", "--ensure"])?;
    let listed = here.phux(&["--socket", own, "status", "--json"])?.json();
    assert_eq!(listed["old_server"]["socket"], beside);
    assert_eq!(listed["old_server"]["panes"], 1, "{listed}");
    assert_eq!(listed["old_server"]["sessions"], 1, "{listed}");
    here.does(&["--socket", beside, "server", "stop", "--yes"])?;
    Ok(())
}
