//! A script where the program of the server should be.

use super::*;

/// It answers everything as a phux does, and the system needs another program to
/// start it. That one is not what was looked at.
#[test]
fn a_script_in_its_place_replaces_nothing() -> Tested {
    let home = tempfile::tempdir()?;
    let installed = home.path().join("phux");
    install(&installed, |at| {
        std::fs::copy(built("phux"), at).map(|_| ())
    })?;
    let server = Server::run_by(home, &installed);
    let at = with(&server, "work", &["cat"]);
    let script = format!("#!/bin/sh\nexec '{}' \"$@\"\n", built("phux").display());
    install(&installed, |at| std::fs::write(at, script))?;
    let said = phux(&server, &["upgrade"]);
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("is not a program itself"), "{said:?}");
    phux(&server, &["send-keys", &at, "first", "Enter"]).ok();
    shows(&server, &at, "first\nfirst");
    // What belongs there is taken again.
    install(&installed, |at| {
        std::fs::copy(built("phux"), at).map(|_| ())
    })?;
    upgrade(&server);
    phux(&server, &["send-keys", &at, "second", "Enter"]).ok();
    shows(&server, &at, "second\nsecond");
    Ok(())
}
