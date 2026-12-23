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
fn a_reconnect_inside_ends_it_and_goes_back_to_the_pane_the_window_showed() {
    let (client, mut desk) = inside();
    if let Some(bare) = &mut desk.bare {
        bare.epoch += 1;
    }
    // The connection is back, and still lists the session: its key holds.
    assert!(desk.settle_bare(&client), "on its way out, not chosen anew");
    assert_eq!(killed(&client), [key(2)]);
    let home = State::Leaving {
        chromeless: true,
        home: true,
    };
    assert_eq!(state(&desk), Some(home));
    end_session(&mut desk, 2);
    desk.settle_bare(&client);
    assert_eq!(client.selected_session(), Some(1));
    let wanted = desk.connection.wanted.as_ref().map(|(pane, _)| pane);
    assert_eq!(wanted, Some(&ResourceId::local(1)), "the pane it had up");
}

#[test]
fn a_create_unanswered_across_a_reconnect_is_not_followed() {
    let (client, mut desk) = fixture();
    desk.switch_bare();
    if let Some(bare) = &mut desk.bare {
        bare.epoch += 1;
    }
    desk.settle_bare(&client);
    assert_eq!(desk.bare, None);
}

#[test]
fn a_replaced_connection_ends_it_on_the_client_that_knew_it() {
    use crate::desk::link::Replacement;

    for policy in [Replacement::Machine, Replacement::Retry] {
        let (client, mut desk) = inside();
        desk.replace_connection(policy);
        assert_eq!(killed(&client), [key(2)], "asked of the old client");
        assert_eq!(desk.bare, None);
    }
}

#[test]
fn a_press_while_another_session_is_on_its_way_does_nothing() {
    let (client, mut desk) = fixture();
    desk.choose_bare_scene("none");
    // The person picked `other`; `work`'s pane is still the one on screen.
    client.attach_session(AttachTarget::ByName("other".into()));
    let _ = sent(&client);
    desk.toggle_bare();
    assert_eq!(desk.bare, None, "no origin to be sure of");
    assert!(created(&client).is_empty());
    // Landed: the press works.
    show(&mut desk, 3);
    desk.toggle_bare();
    assert_eq!(state(&desk), Some(State::Creating));
}

#[test]
fn a_press_counts_its_deadlines_from_now_not_from_the_last_poll() {
    let (client, mut desk) = fixture();
    desk.choose_bare_scene("none");
    // The window last polled at 0 and sat idle; the press comes at 60.
    desk.toggle_bare_at(60.0);
    assert_eq!(state(&desk), Some(State::Creating));
    desk.clock = 60.1;
    desk.settle_bare(&client);
    assert_eq!(
        state(&desk),
        Some(State::Creating),
        "not timed out at birth"
    );
}

#[test]
fn a_pane_of_the_ended_session_still_on_screen_is_not_home() {
    let (client, mut desk) = inside();
    desk.switch_bare();
    // The topology drops the session a drain before its pane leaves the
    // screen.
    if let Some(topology) = &mut desk.connection.topology {
        topology.sessions.retain(|session| session.id != 2);
        topology.panes.retain(|pane| pane.session_id != 2);
    }
    desk.settle_bare(&client);
    assert_eq!(client.selected_session(), Some(1));
    desk.connection.wanted = None;
    desk.settle_bare(&client);
    assert!(desk.bare.is_some(), "the terminal UI's pane is not home");
    show(&mut desk, 1);
    desk.settle_bare(&client);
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
