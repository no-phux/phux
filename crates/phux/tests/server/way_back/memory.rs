//! What the released phux does not know of the last part of an upgrade's file it
//! passes over, and what is missing there it takes for nothing. So this test says
//! it instead.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{Programs, Tested, crosses, makes, puts_between};

/// For another server in Blood alone. Without each of these one in Rust goes on all
/// the same: it reads the settings anew, begins its own log, asks who is there, has
/// no way back, and says of a program that was to begin that it ended.
const FOR_BLOOD: [&str; 6] = ["allowed", "back", "begins", "left", "log", "settings"];

/// One in Rust has it only since #4407. Without it, hooks hear anew what agents do.
const SINCE: [&str; 1] = ["hooks"];

/// Each field that the released one has, and no other that nobody thought about.
#[test]
fn it_is_what_the_released_one_knows() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let here = programs.computer()?;
    let mut server = here.starts(&["--session", "work"])?;
    makes(&here, "runs", &["/bin/cat"])?;
    crosses(&here, server.id(), &programs.blood)?;
    let kept = here.home.path().join("kept");
    let keeps = format!("cp left '{}'; exit 1", kept.display());
    puts_between(&here, &programs.rust, &keeps)?;
    assert_eq!(here.phux(&["upgrade"])?.code, Some(2));

    let file = std::fs::read(kept)?;
    let begins = b"{\"typed\":";
    let at = file.windows(begins.len()).rposition(|part| part == begins);
    let memory: Value = serde_json::from_slice(&file[at.ok_or("no memory")?..])?;
    let has: BTreeSet<_> = memory.as_object().ok_or("no object")?.keys().collect();

    let pin = std::env::var("CARGO_MANIFEST_DIR")? + "/../../.config/released-phux.json";
    let pin: Value = serde_json::from_slice(&std::fs::read(pin)?)?;
    let knows = pin["memory"].as_array().ok_or("no list")?.iter();
    let knows = knows
        .filter_map(Value::as_str)
        .chain(FOR_BLOOD)
        .chain(SINCE);
    let knows: BTreeSet<_> = knows.map(str::to_owned).collect();
    assert_eq!(has, knows.iter().collect());

    crosses(&here, server.id(), &programs.rust)?;
    here.stops()?;
    server.wait()?;
    Ok(())
}
