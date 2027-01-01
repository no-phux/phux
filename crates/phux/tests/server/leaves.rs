//! However a person leaves another computer, the way there is taken away.

use std::error::Error;
use std::os::unix::fs::PermissionsExt as _;

use crate::box_there::Any;
use crate::server::SOON;

/// In place of the client: what it does the first time, and after that it only
/// ends.
#[test]
fn a_way_that_was_left_leaves_no_folder() -> Result<(), Box<dyn Error>> {
    let (near, far) = (Any::start(2), Any::start(2));
    near.adds(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let home = near.home();
    let client = home.join("client");
    // Not in the home: a socket in there has too long a path on a Mac.
    let place = tempfile::tempdir_in("/tmp")?;
    let ways = place.path().to_path_buf();
    for (does, code) in [
        ("exit 0", 0),
        ("exit 3", 1),
        ("exit 143", 143),
        // To go to another session there.
        (
            "while [ \"$1\" != --handoff ]; do shift; done; mkdir -p \"${2%/*}\"; printf 'box\\nwork' > \"$2\"",
            0,
        ),
    ] {
        let mark = home.join("was-there");
        let script = format!(
            "#!/bin/sh\n[ -e '{0}' ] && exit 0\ntouch '{0}'\nls '{1}' > '{2}'\n{does}\n",
            mark.display(),
            ways.display(),
            home.join("seen").display(),
        );
        std::fs::write(&client, script)?;
        std::fs::set_permissions(&client, std::fs::Permissions::from_mode(0o700))?;
        let env = [("PHUX_BLOOD_TUI", &client), ("TMPDIR", &ways)];
        let mut person = near.at_a_terminal_with(&env, "attach", &["box/work"]);
        let ended = person.wait_exit(SOON);
        assert_eq!(ended.exit_code(), code, "{does}: {}", person.painted());
        std::fs::remove_file(mark)?;
        assert!(std::fs::read_to_string(home.join("seen"))?.contains("phux-"));
        let left: Vec<_> = std::fs::read_dir(&ways)?.collect();
        assert!(left.is_empty(), "{does}: {left:?}");
    }
    Ok(())
}
