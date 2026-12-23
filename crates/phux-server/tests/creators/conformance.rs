//! The kit's own checks, with the registry as the core.

use phux_creator_kit::conformance::{Clock, check, check_on};
use phux_creator_kit::{BoardSubject, EchoSubject, StandInSubject, Subject, TimerSubject};

use crate::core::Server;

/// Every check the kit's own host passes with this creator, the registry
/// passes too, and it skips no other.
fn conforms<S: Subject>(make: impl Fn() -> S) {
    let theirs = check(Clock::Paused, &make);
    let ours = check_on(Clock::Paused, Server::new, &make);
    assert_eq!(ours.failures(), Vec::<String>::new(), "{ours}");
    assert_eq!(ours.skipped(), theirs.skipped(), "{ours}");
}

#[test]
fn it_is_a_core_to_a_linked_terminal() {
    conforms(EchoSubject::default);
}

#[test]
fn it_is_a_core_to_a_linked_board() {
    conforms(BoardSubject::default);
}

#[test]
fn it_is_a_core_to_a_program_that_announces() {
    conforms(StandInSubject::default);
}

#[test]
fn it_is_a_core_to_a_program_that_starts_things() {
    conforms(TimerSubject::default);
}
