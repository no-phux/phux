//! On a disk without room the next program could not open the store, and the one
//! before would be gone.

use std::os::unix::fs::PermissionsExt as _;

use crate::cli::{phux, shows, with};
use crate::guests::Tested;
use crate::server::{Server, built};

/// The new program says so itself: what runs may be older than the question.
#[test]
fn nobody_hands_over_on_a_full_disk() -> Tested {
    let home = tempfile::tempdir()?;
    let (installed, tried) = (home.path().join("phux"), home.path().join("tried"));
    std::fs::copy(built("phux"), &installed)?;
    // Not the one that was built: what lies in `target` is another kind of build.
    let program = home.path().join("next");
    std::fs::copy(&installed, &program)?;
    let server = Server::run_by(home, &installed);
    let at = with(&server, "work", &["cat"]);
    let full = server.dir().join("v2.full");
    std::fs::write(&full, "")?;
    let words = format!(
        "#!/bin/sh\nexec '{}' \"$@\" 2>>'{}'\n",
        program.display(),
        tried.display()
    );
    let new = installed.with_extension("new");
    std::fs::write(&new, words)?;
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&new, &installed)?;
    let said = phux(&server, &["upgrade"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("is full; free some space"), "{said:?}");
    let tried = std::fs::read_to_string(tried)?;
    assert!(tried.contains("is full; free some space"), "{tried}");
    phux(&server, &["send-keys", &at, "still here", "Enter"]).ok();
    shows(&server, &at, "still here");
    std::fs::remove_file(full)?;
    std::fs::copy(program, &new)?;
    std::fs::rename(new, &installed)?;
    phux(&server, &["upgrade"]).ok();
    shows(&server, &at, "still here");
    Ok(())
}
