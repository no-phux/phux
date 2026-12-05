//! Creation-time server receipt failures retain the spawned child's ownership.

use std::cell::Cell;
use std::fs;

use nix::errno::Errno;
use nix::sys::wait::{WaitPidFlag, waitpid};
use nix::unistd::Pid;
use serde_json::json;

use super::super::supervise;
use super::{Fixture, ok, read};

#[test]
fn creation_receipt_failure_still_reaps_only_the_spawned_child() {
    let mut fixture = Fixture::new(|_| |_: &[String]| ok());
    // A real, inert OS child: ignores the server arguments and promptly exits.
    // Even an assertion failure cannot leave a running server or sleeper.
    fixture.lane.phux = "/usr/bin/true".into();
    fs::create_dir(fixture.out("server-pid.txt")).unwrap();
    let spawned = Cell::new(None);
    let result = supervise(&mut fixture.lane, |lane| {
        let result = lane.start_server().map(drop);
        spawned.set(lane.server.as_ref().map(std::process::Child::id));
        result
    });
    let failure = result.unwrap_err();
    assert_eq!(
        failure.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::IsADirectory
    );
    let pid = spawned.get().expect("ownership before the receipt write");
    let child = fixture.lane.server.as_mut().unwrap();
    assert_eq!(child.id(), pid);
    // The supervisor, not a later test cleanup, already reaped this exact PID.
    assert_eq!(
        waitpid(
            Pid::from_raw(i32::try_from(pid).unwrap()),
            Some(WaitPidFlag::WNOHANG)
        ),
        Err(Errno::ECHILD)
    );
    assert!(child.try_wait().unwrap().is_some());
    assert_eq!(read(&fixture.out("cleanup.json")), json!({"errors": []}));
    assert!(fixture.out("command-001.timing.json").is_file());
    assert!(fixture.simctl().is_empty());
}
