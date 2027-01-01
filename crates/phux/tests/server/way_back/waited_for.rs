//! The process stays the same between the two servers, so it stays the parent of
//! all that either of them started. Whoever serves has to wait for these, or each
//! stays in the list of processes until the server ends.

use std::process::{Command, Stdio};

use crate::box_there::stands_in;
use crate::guests::Tested;
use crate::server::until;

use super::{Programs, crosses, makes};

/// The number, the state and the program of each process that `parent` started.
pub fn children(parent: u32) -> Vec<(i32, String, String)> {
    let said = Command::new("ps")
        .args(["-axo", "ppid=,pid=,stat=,args="])
        .output();
    let said = said.map_or_default(|said| said.stdout);
    let said = String::from_utf8_lossy(&said);
    let rows = said.lines().filter_map(|row| {
        let mut words = row.split_whitespace();
        let is_its = words.next()?.parse() == Ok(parent);
        let pid = words.next()?.parse().ok()?;
        let state = words.next()?.to_owned();
        is_its.then(|| (pid, state, words.collect::<Vec<_>>().join(" ")))
    });
    rows.collect()
}

/// Whether it has an open way to another computer. In Blood its edge has that.
fn reaches(parent: u32) -> bool {
    let all = children(parent).into_iter();
    let mut all = all.map(|(pid, _, args)| (pid.cast_unsigned(), args));
    all.any(|(pid, args)| args.contains("stdio-bridge") || reaches(pid))
}

/// An upgrade ends the ssh to each linked computer, and the server that begins
/// then did not start it.
#[test]
fn nothing_that_ended_is_left() -> Tested {
    let Some(programs) = Programs::new() else {
        return Ok(());
    };
    let (near, far) = (programs.computer()?, programs.computer()?);
    let mut there = far.starts(&["--session", "work"])?;
    makes(&far, "there", &["/bin/cat"])?;
    stands_in(near.home.path(), &far.command(&[]));
    let config = near.home.path().join(".config/phux/config.toml");
    let linked = "[defaults]\nshell = \"/bin/sh\"\n[[satellites]]\nname = \"box\"\nendpoint = \"ssh://box\"\n";
    std::fs::write(config, linked)?;
    let mut server = near
        .command(&["server", "--session", "work"])
        .env("PHUX_SSH", near.home.path().join("ssh"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    until("the server", || {
        (near.phux(&["ls"]).ok()?.code == Some(0)).then_some(())
    });
    // From Rust to Blood, to Blood again, and back.
    for next in [&programs.blood, &programs.blood, &programs.rust] {
        let mut watch = near.command(&["watch", "--json", "box/@1"]);
        let mut watch = watch.stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        until("it is connected", || reaches(server.id()).then_some(()));
        crosses(&near, server.id(), next)?;
        watch.kill()?;
        watch.wait()?;
        until(
            &format!("all that ended is gone: {}", next.display()),
            || {
                let mut all = children(server.id()).into_iter();
                (!all.any(|(_, state, _)| state.starts_with('Z'))).then_some(())
            },
        );
    }
    // It is still linked there.
    near.does(&["snapshot", "box/@1"])?;
    near.stops()?;
    server.wait()?;
    far.stops()?;
    there.wait()?;
    Ok(())
}
