//! `phux run` with a command that ends the shell it runs in.

use serde_json::Value;

use crate::cli::{phux, with};
use crate::server::Server;

/// The shell's exit code is the command's, also when its block is gone by then.
#[test]
fn a_command_that_ends_its_shell_still_says_its_code() {
    let server = Server::new();
    let shell = with(&server, "work", &["/bin/sh"]);
    let ran = phux(&server, &["run", "--json", &shell, "exit 7"]);
    assert_eq!(ran.code, Some(7), "{ran:?}");
    let said: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(said["exit_code"], 7);
    assert_eq!(said["truncated"], true, "{said}");

    // Now it really is not there.
    let missing = phux(&server, &["run", "--json", &shell, "true"]);
    assert_eq!(missing.code, Some(1), "{missing:?}");
    assert_eq!(missing.refusal().0, "no_such_target");
}

/// One that is kept has a screen to read for good, and no end to wait for.
#[test]
fn a_kept_block_says_the_code_too() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let args = ["spawn", "--retain", "--session", "work", "--", "/bin/sh"];
    let kept = phux(&server, &args);
    let kept = kept.out.trim();
    let ran = phux(&server, &["run", "--timeout", "20", kept, "exit 7"]);
    assert_eq!(ran.code, Some(7), "{ran:?}");
}

#[test]
fn a_shell_that_is_killed_is_not_a_block_that_never_was() {
    let server = Server::new();
    let shell = with(&server, "work", &["/bin/sh"]);
    let ran = phux(&server, &["run", "--json", &shell, "kill -9 $$"]);
    assert_eq!(ran.code, Some(1), "{ran:?}");
    assert!(ran.err.contains("ended while 'kill -9 $$' ran"), "{ran:?}");
    assert_eq!(ran.refusal().0, "outcome_unknown");

    let never = phux(&server, &["run", "--json", "@999", "true"]);
    assert_eq!(never.code, Some(1), "{never:?}");
    assert_eq!(never.refusal().0, "no_such_target");
}

/// Nothing can be typed there any more, and trying again does not help.
#[test]
fn what_has_ended_says_so_and_how_to_go_on() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    for program in [&["/bin/sh"][..], &["true"]] {
        let args = ["spawn", "--retain", "--session", "work", "--"];
        let kept = phux(&server, &[&args[..], program].concat());
        let kept = kept.out.trim();
        if program == ["/bin/sh"] {
            phux(&server, &["run", "--timeout", "20", kept, "exit 7"]);
        }
        phux(&server, &["resource", "wait", "--json", kept]).json();
        for typed in [
            &["run", "--json", kept, "true"][..],
            &["run", "--json", "--force", kept, "true"],
            &["send-keys", "--json", kept, "true", "Enter"],
            &[
                "send-keys",
                "--json",
                "--when-quiet",
                "1",
                "--timeout",
                "3",
                kept,
                "x",
            ],
            &["paste", "--json", kept, "true"],
        ] {
            let said = phux(&server, typed);
            assert_eq!(said.code, Some(2), "{typed:?}: {said:?}");
            assert_eq!(
                said.refusal().1.as_deref(),
                Some("ended"),
                "{typed:?}: {said:?}"
            );
            assert!(said.err.contains("has ended"), "{said:?}");
            for next in ["phux relaunch", "phux restore", "phux spawn"] {
                assert!(said.err.contains(next), "{said:?}");
            }
        }
    }
}
