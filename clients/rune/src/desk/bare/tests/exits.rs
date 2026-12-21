//! Every way out ends the session this window made, by key.

use super::*;

#[test]
fn the_chord_ends_the_session_and_a_second_press_does_nothing() {
    let (client, mut desk) = inside();
    desk.switch_bare();
    assert_eq!(killed(&client), [key(2)]);
    assert_eq!(
        state(&desk),
        Some(State::Leaving {
            chromeless: true,
            home: true
        })
    );
    // A second leave while it is ending: no cut, no second kill.
    desk.toggle_bare();
    desk.switch_bare();
    assert!(killed(&client).is_empty());
    assert!(!desk.features.scenes.cutting(), "no cut for no switch");
    assert_eq!(
        state(&desk),
        Some(State::Leaving {
            chromeless: true,
            home: true
        })
    );
}

#[test]
fn going_elsewhere_by_any_other_way_ends_it_too() {
    // A palette pick, a notification, a phux:// link and the session cycle
    // all select another session; so does picking the origin itself.
    for to in ["other", "work"] {
        let (client, mut desk) = inside();
        client.attach_session(AttachTarget::ByName(to.into()));
        let _ = sent(&client);
        desk.settle_bare(&client);
        assert_eq!(killed(&client), [key(2)], "{to}");
        let left = State::Leaving {
            chromeless: true,
            home: false,
        };
        assert_eq!(state(&desk), Some(left), "{to}");
        // Their pane lands, the session goes: the window stays with them.
        let id = if to == "other" { 3 } else { 1 };
        show(&mut desk, id);
        end_session(&mut desk, 2);
        desk.settle_bare(&client);
        assert_eq!(desk.bare, None, "{to}");
        assert_eq!(client.selected_session(), Some(id), "{to}");
        assert!(killed(&client).is_empty(), "once: {to}");
    }
}

#[test]
fn a_closing_window_ends_it() {
    let (client, mut desk) = inside();
    assert!(desk.drop_bare());
    assert_eq!(killed(&client), [key(2)]);
    assert_eq!(desk.bare, None);
    assert!(!desk.drop_bare(), "nothing left to end");
}

#[test]
fn a_dropped_window_ends_it() {
    let (client, desk) = inside();
    drop(desk);
    assert_eq!(killed(&client), [key(2)]);
}

#[test]
fn a_window_with_no_connection_just_leaves() {
    let (_client, mut desk) = inside();
    desk.connection.client = None;
    desk.toggle_bare();
    assert_eq!(desk.bare, None);
}

#[test]
fn a_session_of_another_connection_is_ended_where_it_is_still_listed() {
    let (client, mut desk) = inside();
    if let Some(bare) = &mut desk.bare {
        bare.epoch += 1;
    }
    desk.settle_bare(&client);
    assert_eq!(killed(&client), [key(2)]);
    assert_eq!(desk.bare, None);
}

#[test]
fn a_leave_during_the_create_is_honoured_when_it_answers() {
    let (client, mut desk) = fixture();
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    let _ = sent(&client);

    desk.toggle_bare();
    assert!(!desk.features.scenes.cutting(), "no cut for no switch");
    assert_eq!(desk.bare, None, "left at once");
    assert_eq!(desk.connection.pending_session, None);
    assert!(killed(&client).is_empty(), "nothing to end by key yet");

    assert!(commit(&client, &mut desk, operation, 0x54));
    assert_eq!(killed(&client), [key(0x54)]);
    assert_eq!(desk.link.created, None, "never selected");
    assert_eq!(client.selected_session(), Some(1));
    assert!(!commit(&client, &mut desk, operation, 0x54), "ended once");
}

#[test]
fn a_leave_while_landing_ends_it_and_keeps_the_origin() {
    let (client, mut desk) = fixture();
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    assert!(commit(&client, &mut desk, operation, 0x55));
    let _ = sent(&client);
    desk.toggle_bare();
    assert_eq!(killed(&client), [key(0x55)]);
    assert_eq!(
        state(&desk),
        Some(State::Leaving {
            chromeless: false,
            home: true
        })
    );
    assert_eq!(desk.link.created, None);
    desk.settle_bare(&client);
    assert_eq!(desk.bare, None);
    assert_eq!(client.selected_session(), Some(1));
}

#[test]
fn picking_another_session_during_the_create_still_ends_what_it_makes() {
    let (client, mut desk) = fixture();
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    // `Desk::show` stops the window following its create.
    desk.link.creating = None;
    let _ = sent(&client);
    desk.settle_bare(&client);
    assert_eq!(desk.bare, None);
    assert!(commit(&client, &mut desk, operation, 0x56));
    assert_eq!(killed(&client), [key(0x56)]);
}

#[test]
fn a_connection_change_during_the_create_still_ends_what_it_makes() {
    let (client, mut desk) = fixture();
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    let _ = sent(&client);
    assert!(desk.retire_session_creation());
    assert_eq!(desk.bare, None);
    assert!(commit(&client, &mut desk, operation, 0x57));
    assert_eq!(killed(&client), [key(0x57)]);
}
