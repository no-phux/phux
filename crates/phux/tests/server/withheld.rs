//! What a person is told when the host withholds something: a folder that the
//! server may not enter, or a service that does not start.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;

use crate::line::Computer;
use crate::server::{SOON, until};

type Tested = Result<(), Box<dyn Error>>;

/// A shell is only where a person types, so it may begin elsewhere. A command
/// would do there what was meant for the folder.
#[test]
fn a_shell_begins_at_home_when_its_folder_is_withheld_and_a_command_does_not() -> Tested {
    let here = Computer::new()?;
    let folder = here.home.path().join("not\u{1b}mine");
    std::fs::create_dir(&folder)?;
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o600))?;
    if std::fs::read_dir(folder.join(".")).is_ok() {
        // Nothing is withheld from root.
        return Ok(());
    }
    let _server = here.starts(&["--session", "first"])?;
    let folder = folder.to_str().ok_or("no folder")?;

    let made = here.phux(&["new", "--json", "-s", "shell", "--cwd", folder])?;
    assert_eq!(made.code, Some(0), "{made:?}");
    here.does(&["send-keys", "shell", "echo \"<$PWD>\"", "Enter"])?;
    let home = format!("<{}>", here.home.path().canonicalize()?.display());
    let shown = until("the shell answers", || {
        let shown = here
            .phux(&["snapshot", "shell"])
            .ok()?
            .out
            .replace('\n', "");
        shown.contains(&home).then_some(shown)
    });
    assert!(shown.contains("phux: can't enter "), "{shown}");
    assert!(shown.contains("not\\u{1b}mine"), "{shown}");

    let made = here.phux(&[
        "new", "--json", "-s", "command", "--cwd", folder, "--", "cat",
    ])?;
    assert_ne!(made.code, Some(0), "{made:?}");
    Ok(())
}

/// At home a command would do what was meant for its folder, also when it is
/// started again. Where it was made will do, if it was elsewhere last.
#[test]
fn a_command_does_not_start_at_home_when_its_folder_is_gone() -> Tested {
    let here = Computer::new()?;
    let _server = here.starts(&["--session", "first"])?;
    let home = here.home.path().canonicalize()?;
    let (made, last) = (home.join("gone\u{1b}made"), home.join("last"));
    let folder = made.to_str().ok_or("no folder")?;
    let does = "pwd >> \"$HOME/ran\"; cd \"$HOME/last\" && \
                printf '\\033]7;file://%s\\007' \"$PWD\"; echo ready; read line";
    let ran = || std::fs::read_to_string(home.join("ran")).unwrap_or_default();
    let start = || {
        let spawn = ["spawn", "--retain", "--session", "first", "--cwd", folder];
        here.phux(&[&spawn[..], &["--", "/bin/sh", "-c", does]].concat())
    };
    let is_refused = |told: &str| {
        for words in ["can't enter \"", "gone\\u{1b}made", "No such file"] {
            assert!(told.contains(words), "{words}: {told}");
        }
    };

    let gone = start()?;
    assert_ne!(gone.code, Some(0), "{gone:?}");
    is_refused(&gone.err);
    assert_eq!(ran(), "");

    std::fs::create_dir(&made)?;
    std::fs::create_dir(&last)?;
    let there = start()?;
    assert_eq!(there.code, Some(0), "{there:?}");
    let at = there.out.trim();
    let ends = || {
        until("it waits", || {
            let shown = here.phux(&["snapshot", at]).ok()?.out;
            shown.contains("ready").then_some(())
        });
        here.does(&["send-keys", at, "Enter"])?;
        until("it ended", || {
            let listed: serde_json::Value =
                serde_json::from_str(&here.phux(&["ls", "--json", "first"]).ok()?.out).ok()?;
            let blocks = listed["blocks"].as_array()?;
            let block = blocks.iter().find(|block| block["at"] == at)?;
            (block["state"] == "ended").then_some(())
        });
        Ok::<_, Box<dyn Error>>(())
    };
    let again = || {
        let mut person = here.at_a_terminal("relaunch", &[at, "--approve-raw"]);
        person.await_painted(&["[y/N]"], SOON);
        person.send(b"y\r");
        person.wait_exit(SOON);
        person.painted()
    };
    ends()?;
    std::fs::remove_dir(&last)?;
    again();
    ends()?;
    let begun = format!("{folder}\n");
    assert_eq!(ran(), begun.repeat(2));

    std::fs::remove_dir(&made)?;
    again();
    until("it says why", || {
        let listed = here.phux(&["ls", "--json", "first"]).ok()?.out;
        listed.contains("can't enter").then_some(())
    });
    assert_eq!(ran(), begun.repeat(2));
    Ok(())
}

/// A tile whose folder is gone when the server starts again stays, says why and
/// holds up no other. Once the folder is back, so is the tile.
#[test]
fn a_tile_whose_folder_is_gone_waits_for_it_and_others_do_not() -> Tested {
    let here = Computer::new()?;
    let folder = here.home.path().join("gone");
    std::fs::create_dir(&folder)?;
    let server = here.starts(&["--session", "other"])?;
    let in_folder = folder.to_str().ok_or("no folder")?;
    // A shell that somebody named starts again without a word of theirs.
    here.does(&[
        "new", "--json", "-s", "work", "--cwd", in_folder, "--", "/bin/sh",
    ])?;
    here.does(&["new", "--json", "-s", "last", "--", "/bin/sh"])?;
    here.stops()?;
    drop(server);
    std::fs::remove_dir(&folder)?;

    let _server = here.starts(&[])?;
    let block = |session: &str| {
        let listed = here.phux(&["ls", "--json", session]).ok()?.out;
        let listed: serde_json::Value = serde_json::from_str(&listed).ok()?;
        listed["blocks"].as_array()?.first().cloned()
    };
    let is = |session: &str, state: &str| {
        until(&format!("{session} is {state}"), || {
            let block = block(session)?;
            (block["state"] == state).then_some(block)
        })
    };
    is("other", "running");
    is("last", "running");
    let gone = is("work", "ended");
    let at = gone["at"].as_str().ok_or("no number")?;
    let note = gone["note"].as_str().unwrap_or_default();
    assert!(note.contains("can't enter"), "{gone}");

    here.phux(&["relaunch", at])?;
    assert_eq!(is("work", "ended")["at"], gone["at"]);
    std::fs::create_dir(&folder)?;
    until("it may start", || {
        (here.phux(&["relaunch", at]).ok()?.code == Some(0)).then_some(())
    });
    assert_eq!(is("work", "running")["at"], gone["at"]);
    Ok(())
}

/// Stand-ins for the tools of systemd, whose unit is `state`.
#[cfg(target_os = "linux")]
fn with_a_unit(here: &Computer, state: &str) -> Result<std::process::Output, Box<dyn Error>> {
    let unit = here.phux(&["service", "install", "--print"])?;
    assert_eq!(unit.code, Some(0), "{unit:?}");
    let units = here.home.path().join(".config/systemd/user");
    std::fs::create_dir_all(&units)?;
    std::fs::write(units.join("phux-dev.service"), unit.out)?;
    let bin = here.home.path().join("bin");
    std::fs::create_dir_all(&bin)?;
    let journal = "case \"$*\" in\n\
        *'USER_UNIT=phux-dev.service USER_INVOCATION_ID=abc123 -p err'*)\n\
        echo 'phux-dev.service: Unable to locate executable /gone/phux';;\nesac\n";
    for (tool, does) in [
        (
            "systemctl",
            format!("[ \"$2\" = show ] || exit 3\nprintf '{state}'\n").as_str(),
        ),
        ("journalctl", journal),
    ] {
        crate::common::write_executable(bin.join(tool), format!("#!/bin/sh\n{does}"));
    }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    Ok(here.command(&["ls"]).env("PATH", path).output()?)
}

#[cfg(target_os = "linux")]
#[test]
fn a_service_that_fails_says_why_and_one_that_was_stopped_does_not() -> Tested {
    let here = Computer::new()?;
    for (state, fails) in [
        ("ActiveState=failed\\nResult=exit-code\\n", true),
        // It waits to be started once more.
        ("ActiveState=activating\\nResult=exit-code\\n", true),
        ("ActiveState=inactive\\nResult=success\\n", false),
    ] {
        let said = with_a_unit(&here, &format!("{state}InvocationID=abc123\\n"))?;
        let err = String::from_utf8(said.stderr)?;
        assert_eq!(said.status.code(), Some(1), "{err}");
        assert!(err.contains("no server running at "), "{err}");
        for told in [
            "phux-dev.service failed: Unable to locate executable /gone/phux",
            "journalctl --user -u phux-dev.service",
        ] {
            assert_eq!(err.contains(told), fails, "{state}: {err}");
        }
    }
    Ok(())
}
