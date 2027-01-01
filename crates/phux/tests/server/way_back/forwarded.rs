//! A port that somebody forwards: what was open closes, and it listens on.

use crate::forwards::{Runs, echoes, says_back};
use crate::server::until;

use super::{Programs, Tested, crosses};

#[test]
fn a_forward_goes_on_by_itself() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    let to = format!("0:localhost:{}", echoes());
    let mut all = Vec::new();
    for next in [&programs.blood, &programs.rust] {
        // One by each program, and both are there after the change.
        let runs = Runs::new(here.command(&["forward", "-L", &to]));
        let port = runs.port();
        assert_eq!(says_back(port, b"before")?, b"before");
        all.push((runs, port));
        crosses(&here, server.id(), next)?;
        for (_, port) in &all {
            until("the forward again", || {
                let said = says_back(*port, b"after").ok()?;
                (said == b"after").then_some(())
            });
        }
    }
    drop(all);
    here.stops()?;
    server.wait()?;
    Ok(())
}
