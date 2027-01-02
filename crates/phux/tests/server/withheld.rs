//! What a person is told when the host withholds something: a folder that the
//! server may not enter, or a service that does not start.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;

use crate::line::Computer;
use crate::server::until;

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
