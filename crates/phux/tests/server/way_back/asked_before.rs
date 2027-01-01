//! What the released phux never wrote down, and a later start has to know.

use crate::guests::Tested;
use crate::server::until;

use super::{Programs, crosses, makes, shows};

/// A question that was open before the upgrade is lost at the next start, and
/// that is said there.
#[test]
fn a_question_from_before_the_upgrade_is_not_lost_without_a_word() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    let at = makes(&here, "asker", &["/bin/sh"])?;
    here.does(&["ask", "--id", "cold", &at, "Drop them?"])?;
    crosses(&here, server.id(), &programs.blood)?;
    until("the question", || {
        let open = here.phux(&["agent", "questions", &at]).ok()?;
        open.out.contains("Drop them?").then_some(())
    });
    here.stops()?;
    server.wait()?;
    let mut server = here.starts(&["--session", "work"])?;
    shows(&here, &at, "\"cold\"");
    let said = here.phux(&["ask", "--result", "cold", &at])?;
    assert!(said.err.contains("ended since"), "{said:?}");
    here.stops()?;
    server.wait()?;
    Ok(())
}
