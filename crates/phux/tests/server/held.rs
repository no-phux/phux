//! A device whose grant has a right that the owner approves each time.

use std::error::Error;
use std::process::{Child, Stdio};

use serde_json::Value;

use crate::devices::dials;
use crate::line::Computer;
use crate::phone::Paired;
use crate::server::until;

type Tested<T = ()> = Result<T, Box<dyn Error>>;

const ASKS_FIRST: &str = "inventory,observe,input,bind,?signal,?terminate@global";

/// The device wants the block to end.
fn kills(paired: &Paired, at: &str) -> Tested<Child> {
    let block = format!("near/{at}");
    let mut kill = paired.here.command(&["kill", "--yes", "--json", &block]);
    let kill = kill.stdout(Stdio::piped()).stderr(Stdio::piped());
    Ok(kill.spawn()?)
}

/// The one request that waits, once it does.
fn waits(here: &Computer) -> Value {
    until("something waits", || {
        let listed = here.phux(&["approvals", "--json"]).ok()?.json();
        listed["approvals"].as_array()?.first().cloned()
    })
}

#[test]
fn it_waits_for_the_word_of_the_owner() -> Tested {
    let mut paired = Paired::at(Computer::socket, |_| Ok(ASKS_FIRST.to_owned()))?;
    let here = &paired.here;
    let config = here.home.path().join(".config/phux/config.toml");
    dials(
        &config,
        "near",
        &format!("quic://{}", paired.quic),
        &paired.trust,
    )?;
    let made = here.phux(&["spawn", "--json", "--session", "work", "--", "cat"])?;
    let at = format!("@{}", made.json()["terminal_id"]);

    // Without a word of its own it asks nobody.
    let said = here.phux(&["kill", &format!("near/{at}")])?;
    assert_eq!(said.code, Some(2), "{said:?}");
    assert!(said.err.contains("--yes"), "{said:?}");
    let listed = here.phux(&["approvals", "--json"])?.json();
    assert_eq!(listed["approvals"], serde_json::json!([]));

    for (says, is_done) in [("deny", false), ("approve", true)] {
        let kill = kills(&paired, &at)?;
        let asked = waits(here);
        assert_eq!(asked["requester"]["credential_id"], *paired.device);
        let shown = asked["says"].as_str().ok_or("no words")?;
        assert!(shown.contains(&at), "{asked}");
        here.does(&["snapshot", &at])?;

        let id = asked["id"].as_str().ok_or("no id")?;
        // It can not say yes to itself.
        let own = here.phux(&["approve", "--yes", "--json", "--remote", "near", id])?;
        assert_ne!(own.code, Some(0), "{own:?}");
        let mut words = vec![says, "--json", id];
        if is_done {
            words.push("--yes");
        }
        let decided = here.phux(&words)?.json();
        assert_eq!(
            (&decided["id"], &decided["decision"]),
            (&id.into(), &says.into())
        );
        let killed = kill.wait_with_output()?;
        assert_eq!(killed.status.success(), is_done, "{killed:?}");
        let is_there = here.phux(&["snapshot", &at])?.code == Some(0);
        assert_eq!(is_there, !is_done);
    }
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
