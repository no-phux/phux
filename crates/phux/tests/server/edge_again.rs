//! The programs of phux itself beside its server: one that is killed comes
//! again, and nothing else ends.

use rustix::process::{Pid, Signal, kill_process};

use crate::guests::{Host, Tested};
use crate::line::Computer;
use crate::page::ends::children;
use crate::server::until;

/// The one that lets others in, and the one that writes the log of what
/// happens. They are one program, and a server in Rust has neither.
#[test]
fn a_killed_edge_is_started_again_and_the_log_says_so() -> Tested {
    if std::env::var_os("PHUX_TEST_SERVER").is_none() {
        return Ok(());
    }
    let mut host = Host::new()?;
    let pair = host.invites(&["plan", "--as", "Ana"]);
    let ana = Computer::new()?;
    ana.does(&["host", "add", "box", "--code", &host.link(&pair)?])?;
    let sees = |when: &str| {
        until(when, || {
            let listed = ana.phux(&["ls", "--remote", "box"]).ok()?;
            listed.out.contains("plan").then_some(())
        });
    };
    sees("before");
    let server = host.server.id();
    for logs in [false, true] {
        let edge = || {
            let all = children(server).into_iter();
            let mut own = all.filter(|(_, args)| args.contains("phux-edge"));
            let found = own.find(|(_, args)| args.contains(" --log ") == logs);
            found.map(|(pid, _)| pid)
        };
        let first = until("it is there", edge);
        let pid = Pid::from_raw(first.try_into()?).ok_or("no process")?;
        kill_process(pid, Signal::KILL)?;
        until("another one is there", || {
            edge().filter(|pid| *pid != first)
        });
        sees(if logs {
            "without the writer"
        } else {
            "after the edge"
        });
    }
    assert!(host.server.try_wait()?.is_none(), "the server ended");
    let listed = host.here.phux(&["ls"])?;
    assert!(listed.out.contains("secret"), "{listed:?}");
    until("the log says so", || {
        let said = host.here.phux(&["audit", "tail", "--json"]).ok()?;
        said.out.contains("EDGE_ENDED").then_some(())
    });
    Ok(())
}
