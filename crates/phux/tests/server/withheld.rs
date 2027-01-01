//! What a person is told when the host withholds a folder from the server.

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
