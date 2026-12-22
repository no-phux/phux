//! The round trip against a connection: the create, the landing, the way
//! back.

use super::*;

/// A window of a known size whose chrome-less band is `band` tall.
fn sized(desk: &mut Desk, band: f32) {
    desk.window_w = 1000.0;
    desk.window_h = 700.0;
    desk.features.scenes.bare.measure_band(band);
}

#[test]
fn the_session_is_created_at_the_chrome_less_windows_grid() {
    let (client, mut desk) = fixture();
    sized(&mut desk, 28.0);
    let pad = crate::ui::PAD;
    let fit = desk
        .metrics()
        .fit([1000.0 - 2.0 * pad, 700.0 - 28.0 - 2.0 * pad]);
    assert_eq!(desk.bare_grid(), Some(fit));
    assert_ne!(fit, (80, 24), "not the host's default grid");

    desk.switch_bare();

    let made = created(&client);
    let [(name, lifetime, launch)] = made.as_slice() else {
        panic!("one create: {made:?}")
    };
    assert_eq!(name, "tui-2", "`tui` is taken");
    assert_eq!(*lifetime, SessionLifetime::Ephemeral);
    assert_eq!(launch.size, Some(fit), "born at the window's grid");
    assert_eq!(launch.command.last().map(String::as_str), Some("work"));
    assert_eq!(state(&desk), Some(State::Creating));
    assert!(!desk.bare_chromeless(), "the origin keeps its chrome");
}

#[test]
fn a_window_with_no_size_yet_asks_for_none() {
    let (_client, desk) = fixture();
    assert_eq!(desk.bare_grid(), None);
    let metrics = desk.metrics();
    assert_eq!(enter::grid(&metrics, [0.0, 0.0], 0.0, 10.0), None);
    assert_eq!(
        enter::grid(&metrics, [400.0, 300.0], 30.0, 10.0),
        Some(metrics.fit([380.0, 250.0]))
    );
}

#[test]
fn the_window_lands_on_the_made_session_and_drops_its_chrome_then() {
    let (client, mut desk) = fixture();
    sized(&mut desk, 0.0);
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    assert!(commit(&client, &mut desk, operation, 0x51));
    assert_eq!(state(&desk), Some(State::Landing { listed: false }));
    assert_eq!(
        desk.bare.as_ref().and_then(|bare| bare.key),
        Some(key(0x51))
    );
    assert!(!desk.bare_chromeless());

    list_made(&mut desk, 0x51);
    desk.settle_bare(&client);
    assert_eq!(state(&desk), Some(State::Landing { listed: true }));
    assert!(!desk.bare_landed(), "its pane is not on screen yet");

    show(&mut desk, 4);
    assert!(desk.bare_landed());
    assert_eq!(state(&desk), Some(State::Shown));
    assert!(desk.bare_chromeless());
    assert!(killed(&client).is_empty());
    super::reap::release(key(0x51));
}

#[test]
fn the_bare_session_is_never_the_windows_home() {
    let (client, mut desk) = inside();
    desk.link.home = Some(("work".to_owned(), Some(key(1))));
    desk.settle_home(&client);
    assert_eq!(desk.link.home, Some(("work".to_owned(), Some(key(1)))));
    assert_eq!(state(&desk), Some(State::Shown));
}

#[test]
fn a_renamed_origin_is_returned_to_by_key_at_the_pane_it_showed() {
    let (client, mut desk) = inside();
    if let Some(topology) = &mut desk.connection.topology {
        topology.sessions[0].name = "renamed inside".to_owned();
    }
    // The terminal UI detaches: its session ends with it.
    end_session(&mut desk, 2);
    desk.settle_bare(&client);
    assert_eq!(
        state(&desk),
        Some(State::Leaving {
            chromeless: true,
            home: true
        })
    );
    assert!(killed(&client).is_empty(), "it ended itself");

    desk.settle_bare(&client);
    assert_eq!(client.selected_session(), Some(1), "by key, not by name");
    assert!(
        !desk.bare_chromeless(),
        "home is drawn with its chrome from its first frame"
    );
    assert!(desk.bare.is_some(), "until home is on screen");

    show(&mut desk, 1);
    desk.settle_bare(&client);
    assert_eq!(desk.bare, None);
    assert!(!desk.bare_chromeless());
}

#[test]
fn the_return_asks_for_the_pane_the_window_was_showing() {
    let (client, mut desk) = inside();
    // `work` has a second pane, and it is the one the window had up.
    let other = ResourceId::local(9);
    if let Some(topology) = &mut desk.connection.topology {
        let pane = crate::test_support::server::bare_pane(9, 1, "work");
        topology.panes.push(pane);
    }
    if let Some(bare) = &mut desk.bare {
        bare.origin.pane = Some(other.clone());
    }
    end_session(&mut desk, 2);
    desk.settle_bare(&client);
    desk.settle_bare(&client);
    let wanted = desk.connection.wanted.as_ref().map(|(pane, _)| pane);
    assert_eq!(wanted, Some(&other));
}

#[test]
fn an_origin_that_is_gone_leaves_the_choice_to_the_window() {
    let (client, mut desk) = inside();
    end_session(&mut desk, 2);
    end_session(&mut desk, 1);
    desk.settle_bare(&client);
    desk.settle_bare(&client);
    assert_eq!(desk.bare, None, "nowhere to go back to: chrome returns");
}

#[test]
fn a_create_that_never_answers_times_out_and_its_session_is_ended_late() {
    let (client, mut desk) = fixture();
    sized(&mut desk, 0.0);
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    let _ = sent(&client);
    desk.clock = CREATE_MAX + 0.1;
    desk.settle_bare(&client);
    assert_eq!(desk.bare, None);
    assert!(!desk.bare_chromeless());
    assert_eq!(
        desk.connection.pending_session, None,
        "nothing is waited for"
    );
    assert!(crate::test_support::notice(&desk).contains("didn’t start"));
    // The toggle works again at once.
    desk.switch_bare();
    assert_eq!(state(&desk), Some(State::Creating));
    let _ = sent(&client);

    // The late answer names the session: it is ended, never selected.
    assert!(commit(&client, &mut desk, operation, 0x52));
    assert_eq!(killed(&client), [key(0x52)]);
    assert_eq!(client.selected_session(), Some(1));
    assert_eq!(state(&desk), Some(State::Creating), "the new trip goes on");
}

#[test]
fn a_session_that_never_lands_times_out_and_restores_the_window() {
    let (client, mut desk) = fixture();
    sized(&mut desk, 0.0);
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    assert!(commit(&client, &mut desk, operation, 0x53));
    let _ = sent(&client);
    desk.clock = LAND_MAX + 0.1;
    desk.settle_bare(&client);
    assert_eq!(killed(&client), [key(0x53)], "ended by key");
    assert_eq!(
        state(&desk),
        Some(State::Leaving {
            chromeless: false,
            home: true
        })
    );
    assert_eq!(desk.link.created, None, "the window stops following it");
    assert_eq!(desk.connection.pending_session, None);
    assert!(crate::test_support::notice(&desk).contains("didn’t start"));
    // The origin never left the screen: the trip is over.
    desk.settle_bare(&client);
    assert_eq!(desk.bare, None);
    assert_eq!(client.selected_session(), Some(1));
}

#[test]
fn a_refused_create_leaves_nothing_behind() {
    let (client, mut desk) = fixture();
    sized(&mut desk, 0.0);
    desk.switch_bare();
    let Some(operation) = desk.link.creating else {
        panic!("a create in flight")
    };
    let _ = sent(&client);
    let lost = OrgOutcome::NotSent {
        reason: "closed".to_owned(),
    };
    assert!(desk.session_creation_outcome(&client, operation, &lost));
    assert_eq!(desk.bare, None);
    assert!(killed(&client).is_empty());
}
