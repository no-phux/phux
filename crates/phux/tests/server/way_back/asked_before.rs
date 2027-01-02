//! What the released phux never wrote down, and a later start has to know.

use crate::guests::Tested;
use crate::server::until;

use super::{Programs, crosses, makes, puts_between, says, shows};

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

/// The released one reads a list of what each terminal was asked, also of one
/// that was asked nothing, and takes over nothing when one of them is no list.
#[test]
fn who_was_asked_and_who_was_not_go_back_together() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    let at = makes(&here, "asker", &["/bin/sh"])?;
    let quiet = makes(&here, "quiet", &["/bin/cat"])?;
    crosses(&here, server.id(), &programs.blood)?;
    here.does(&["ask", "--id", "later", &at, "Keep them?"])?;

    let kept = here.home.path().join("kept");
    let keeps = format!("cp left '{}'; exit 1", kept.display());
    puts_between(&here, &programs.rust, &keeps)?;
    assert_eq!(here.phux(&["upgrade"])?.code, Some(2));
    let file = std::fs::read(kept)?;
    let file = String::from_utf8_lossy(&file);
    for form in ["\"asked\":[]", "\"asked\":[{\"id\":\"later\""] {
        assert!(file.contains(form), "no {form}");
    }

    crosses(&here, server.id(), &programs.rust)?;
    let open = says(&here, &["agent", "questions", &at])?;
    assert!(open.contains("Keep them?"), "{open}");
    let none = says(&here, &["agent", "questions", &quiet])?;
    assert!(!none.contains("Keep them?"), "{none}");
    // It knows the question itself, and not only what the screen shows.
    here.stops()?;
    server.wait()?;
    let mut server = here.starts(&["--session", "work"])?;
    shows(&here, &at, "\"later\"");
    let said = here.phux(&["ask", "--result", "later", &at])?;
    assert!(said.err.contains("ended since"), "{said:?}");
    here.stops()?;
    server.wait()?;
    Ok(())
}
