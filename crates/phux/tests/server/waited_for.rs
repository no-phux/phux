//! What a server started and did not see end before its upgrade. The process
//! stays its parent, so whoever takes over has to wait for it.

use std::error::Error;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::box_there::Any;
use crate::cli::{phux, with};
use crate::person::configure;
use crate::server::{SOON, Server, until};

type Tested = Result<(), Box<dyn Error>>;

/// The state and the program of each process that `parent` started, and of what
/// those started: another program may hold the way to a linked computer.
fn children(parent: u32) -> Vec<(String, String)> {
    let said = Command::new("ps")
        .args(["-axo", "pid=,ppid=,stat=,args="])
        .output();
    let said = said.map_or_default(|said| said.stdout);
    let said = String::from_utf8_lossy(&said);
    let rows = said.lines().filter_map(|row| {
        let mut words = row.split_whitespace();
        let (pid, up): (u32, u32) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
        let state = words.next()?.to_owned();
        Some((pid, up, state, words.collect::<Vec<_>>().join(" ")))
    });
    let rows: Vec<_> = rows.collect();
    let (mut above, mut below) = (vec![parent], Vec::new());
    while let Some(parent) = above.pop() {
        for (pid, _, state, args) in rows.iter().filter(|row| row.1 == parent) {
            above.push(*pid);
            below.push((state.clone(), args.clone()));
        }
    }
    below
}

fn has(server: &Server, program: &str) -> bool {
    let all = children(server.pid());
    all.iter().any(|(_, args)| args.contains(program))
}

/// Nothing that ended is left, looked at after all that ends with an upgrade did.
fn none_is_left(server: &Server) {
    let end = Instant::now() + SOON;
    loop {
        let all = children(server.pid());
        if !all.iter().any(|(state, _)| state.starts_with('Z')) {
            return;
        }
        assert!(Instant::now() < end, "one that ended is left: {all:#?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Each open connection to a linked computer is an ssh, and an upgrade ends it.
#[test]
fn the_way_to_a_linked_computer() -> Tested {
    let (near, far) = (Any::start(2), Any::start(2));
    near.links(&far);
    far.does(&["new", "--json", "-s", "work", "--", "/bin/cat"]);
    let Any::Two(server) = &near else {
        return Err("it is another server".into());
    };
    for _ in 0..2 {
        let mut watch = near.command(&["watch", "--json", "box/@1"]);
        let mut watch = watch.stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        until("it is connected", || {
            has(server, "stdio-bridge").then_some(())
        });
        near.does(&["upgrade"]);
        watch.kill()?;
        watch.wait()?;
        none_is_left(server);
    }
    Ok(())
}

/// Its terminal alone waits for a program that goes on, and says how it ended.
#[test]
fn a_program_that_ends_after_it() -> Tested {
    let home = tempfile::tempdir()?;
    let run = "echo $PHUX_EXIT_CODE >> $HOME/heard";
    let hook = format!("[[hooks.pane-exit]]\naction = {{ kind = \"run\", command = \"{run}\" }}\n");
    configure(home.path(), &hook)?;
    let server = Server::at(home);
    let at = with(&server, "work", &["/bin/sh", "-c", "read -r x; exit 7"]);
    phux(&server, &["upgrade"]).ok();
    phux(&server, &["send-keys", &at, "x", "Enter"]).ok();
    let heard = until("how it ended", || {
        let heard = std::fs::read_to_string(server.home.path().join("heard")).ok()?;
        heard.ends_with('\n').then_some(heard)
    });
    assert_eq!(heard, "7\n");
    none_is_left(&server);
    Ok(())
}
