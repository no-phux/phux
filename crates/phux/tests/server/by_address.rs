//! A server that a person shows by its address, over QUIC.

use std::error::Error;

use crate::box_there::adds_up;
use crate::client::{Client, same};
use crate::common::PtyAttach;
use crate::line::Computer;
use crate::phone::Paired;
use crate::server::{SOON, until};

type Tested = Result<(), Box<dyn Error>>;

pub fn starts() -> Result<Paired, Box<dyn Error>> {
    Paired::at(Computer::socket, |_| {
        Ok("inventory,observe,create,bind,input,signal,organize@global".to_owned())
    })
}

/// Its session `work`.
pub fn shows(paired: &Paired) -> Result<PtyAttach, Box<dyn Error>> {
    let token = std::fs::read_to_string(paired.here.home.path().join("token"))?;
    let of = |key: &str| {
        let mut lines = paired.trust.lines();
        let value = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(" = "));
        value
            .map(|value| value.trim_matches('"'))
            .ok_or("no such line")
    };
    let (cert, key) = (of("client-cert")?, of("client-key")?);
    let env = [("PHUX_WORKLOAD_CERT", cert), ("PHUX_WORKLOAD_KEY", key)];
    let quic = paired.quic.to_string();
    let args = [
        "--quic",
        &quic,
        "--token",
        token.trim(),
        "--cert-fingerprint",
        &paired.pin,
        "work",
    ];
    Ok(paired.here.at_a_terminal_with(&env, "attach", &args))
}

/// How wide the program of the first block is told that it is.
fn width(paired: &Paired) -> Option<u64> {
    let said = paired.here.phux(&["snapshot", "--json", "@1"]).ok()?;
    let screen: serde_json::Value = serde_json::from_str(&said.out).ok()?;
    screen["cols"].as_u64()
}

#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn what_is_left_after_a_block_ended_has_all_the_room() -> Tested {
    let mut paired = starts()?;
    adds_up(&mut shows(&paired)?, "40+2", "42");
    let alone = width(&paired).ok_or("no width")?;
    let beside = [
        "spawn", "--json", "--target", "work", "--split", "vertical", "--", "/bin/cat",
    ];
    paired.here.does(&beside)?;
    adds_up(&mut shows(&paired)?, "50+5", "55");
    assert!(width(&paired).ok_or("no width")? < alone);

    // With nobody there.
    paired.here.does(&["kill", "--yes", "@2"])?;
    adds_up(&mut shows(&paired)?, "60+6", "66");
    assert_eq!(width(&paired), Some(alone));
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}

#[test]
#[ignore = "needs the terminal client; a judge of `just blood-tui-check`"]
fn tabs_that_were_made_there_stay() -> Tested {
    let mut paired = starts()?;
    let mut observer = Client::new(&paired.here.socket());
    let host = observer.host_view();
    let work = host
        .sessions
        .iter()
        .find(|s| s.session.name == "work")
        .ok_or("no work")?;
    observer.watch(same(&work.session.key));
    let tabs = |count: usize| {
        until("the tabs", || {
            let said = paired.here.phux(&["ls", "--json", "work"]).ok()?;
            let listed: serde_json::Value = serde_json::from_str(&said.out).ok()?;
            let blocks = listed["blocks"].as_array()?.iter();
            let tabs: Vec<_> = blocks.map(|one| one["place"]["tab"].to_string()).collect();
            (tabs.len() == count).then_some(tabs)
        })
    };
    let mut person = shows(&paired)?;
    person.await_painted(&["work"], SOON);
    tabs(1);
    for (count, name) in [(2, "first-job"), (3, "second-job")] {
        person.send(b"\x01c");
        tabs(count);
        person.send(format!("\x01,{name}\r").as_bytes());
        // A repaint can reuse the last letters of the previous title. Wait
        // for the server to resolve the name, then check both on a fresh draw.
        observer.until("the named tab", |client| {
            let view = client.mirror.view().unwrap();
            view.tabs().any(|tab| tab.name.as_deref() == Some(name))
        });
    }
    let before = tabs(3);
    drop(observer);
    person.send(b"\x01d");
    assert!(person.wait_exit(SOON).success(), "{}", person.painted());
    let mut person = shows(&paired)?;
    person.await_painted(&["first-job", "second-job"], SOON);
    assert_eq!(tabs(3), before);
    person.send(b"\x01d");
    assert!(person.wait_exit(SOON).success());
    paired.here.stops()?;
    paired.server.wait()?;
    Ok(())
}
