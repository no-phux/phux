//! An older server, and what somebody with a newer phux is told of it.

use std::path::PathBuf;

use crate::guests::Tested;
use crate::server::built;

use super::{Programs, installs};

/// `phux upgrade` starts the server's own program again, so it helps only when
/// that is another one by now. While the released phux has the version of this
/// one, nobody is older and there is nothing to judge.
#[test]
fn only_what_an_upgrade_takes_along_is_said_to_be() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let mut here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    let own = here.program.clone();
    let version = here.phux(&["--version"])?.out;
    if version.trim() == format!("phux {}", env!("CARGO_PKG_VERSION")) {
        here.stops()?;
        server.wait()?;
        return Ok(());
    }
    for newer in [&programs.blood, &PathBuf::from(built("phux"))] {
        here.program.clone_from(newer);
        let said = here.phux(&["status"])?.out;
        let told = format!("the server runs {}, of another installation", own.display());
        assert!(said.contains(&told), "{said}");
        assert!(!said.contains("takes it along"), "{said}");
    }
    here.program.clone_from(&own);
    if cfg!(target_os = "linux") {
        installs(&here, &programs.blood)?;
        here.program.clone_from(&programs.blood);
        let said = here.phux(&["status"])?.out;
        assert!(said.contains("upgrade` takes it along"), "{said}");
        here.program = own;
    }
    here.stops()?;
    server.wait()?;
    Ok(())
}
