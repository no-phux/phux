//! The round trip while the connection is down: nothing can be seen of the
//! session, so nothing is waited for past a deadline, and the window is
//! never left without its chrome.

use super::*;

#[test]
fn a_leave_with_the_connection_down_restores_the_window_at_once() {
    let (_client, mut desk) = inside();
    // The transport dropped; the same client is reconnecting.
    desk.connection.status = Status::Connecting;
    desk.choose_bare_scene("none");
    desk.toggle_bare();
    assert_eq!(desk.bare, None, "no session can be seen to end");
    assert!(!desk.bare_chromeless());
    assert!(!desk.bare_holds_fit(&ResourceId::local(1)));
}

#[test]
fn an_ending_the_connection_dropped_under_gives_up_at_its_deadline() {
    let (_client, mut desk) = inside();
    desk.switch_bare();
    assert!(desk.bare_chromeless());
    // The kill went out; then the transport dropped. No attached poll
    // carries the round trip on, so only its deadline can end it.
    desk.connection.status = Status::Connecting;
    desk.clock = LEAVE_MAX + RETURN_MAX - 0.1;
    desk.expire_bare();
    assert!(desk.bare.is_some(), "not before its deadline");
    desk.clock = LEAVE_MAX + RETURN_MAX;
    desk.expire_bare();
    assert_eq!(desk.bare, None);
    assert!(!desk.bare_chromeless());
}

#[test]
fn a_create_the_connection_dropped_under_gives_up_at_its_deadline() {
    let (client, mut desk) = fixture();
    desk.switch_bare();
    let _ = sent(&client);
    desk.connection.status = Status::Connecting;
    desk.clock = CREATE_MAX;
    desk.expire_bare();
    assert_eq!(desk.bare, None);
    assert!(crate::test_support::notice(&desk).contains("didn’t start"));
    assert!(!desk.bare_holds_fit(&ResourceId::local(1)));
}

#[test]
fn the_round_trip_asks_to_be_woken_only_for_its_next_deadline() {
    let (_client, mut desk) = inside();
    assert_eq!(desk.bare_wake(), None, "inside, nothing is waited for");
    desk.switch_bare();
    assert_eq!(desk.bare_wake(), Some(LEAVE_MAX));
    desk.clock = LEAVE_MAX + 0.5;
    assert_eq!(desk.bare_wake(), Some(RETURN_MAX - 0.5));
    desk.bare = None;
    assert_eq!(desk.bare_wake(), None);
}

#[test]
fn a_session_this_app_made_is_never_home_even_once_its_round_trip_is_over() {
    let (client, mut desk) = inside();
    desk.claim_bare(key(2));
    desk.link.home = Some(("work".to_owned(), Some(key(1))));
    // The connection dropped under a leave: the round trip is over, and
    // the session is still listed and selected when the connection is back.
    desk.connection.status = Status::Connecting;
    desk.choose_bare_scene("none");
    desk.toggle_bare();
    assert_eq!(desk.bare, None);
    desk.connection.status = Status::Attached;
    desk.settle_home(&client);
    assert_eq!(desk.link.home, Some(("work".to_owned(), Some(key(1)))));
    desk.forget_bare_made(key(2));
}
