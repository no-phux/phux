//! What a program says of itself is not believed unless a person wants it.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use super::{EDITOR, Home, Tested, has_said};
use crate::server::until;

#[test]
fn how_a_program_goes_on_is_not_kept_when_that_is_off() -> Tested {
    let mut home = Home::new("[defaults]\nshell = \"/bin/sh\"\n")?;
    let ed = home.home.path().join("ed");
    fs::write(&ed, EDITOR)?;
    fs::set_permissions(&ed, fs::Permissions::from_mode(0o755))?;
    let made = home.phux(&["new", "--json", "-s", "work"]).json();
    let pane = format!("@{}", made["terminal_id"]);
    let shows = |home: &Home, line: &str, text: &str| {
        let typed = home.phux(&["send-keys", &pane, line, "Enter"]);
        assert_eq!(typed.code, Some(0), "{typed:?}");
        until(text, || {
            let said = home.phux(&["snapshot", &pane]);
            said.out.contains(text).then_some(())
        });
    };
    shows(&home, "echo \"<${OSC7577_TOKEN-none}>\"", "<none>");
    shows(&home, &format!("{} new done", ed.display()), "it is open");
    // A server that is told to end writes down what it knows.
    home.end(libc::SIGTERM)?;
    assert!(!has_said(&home.home.path().join(".local/state"))?);
    home.child = Home::start(&home.home)?;
    // It lets others in before it has started all that ran.
    until("its shell", || {
        let listed = home.phux(&["ls", "--json"]).json();
        let mut all = listed["blocks"].as_array()?.iter();
        all.any(|one| one["at"] == *pane && one["state"] == "running")
            .then_some(())
    });
    shows(&home, "echo $((40+2))", "42");
    home.ran(&["ed new"]);
    Ok(())
}
