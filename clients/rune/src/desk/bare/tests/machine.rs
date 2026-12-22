//! Each transition of the round trip, from what one poll sees.

use super::super::settle::{Next, Screen, Seen, Selected, step};
use super::*;

/// The session listed and selected, nothing of it on screen, no time gone.
const fn seen() -> Seen {
    Seen {
        listed: true,
        screen: Screen::Other,
        selected: Selected::Bare,
        orphaned: false,
        waited: 0.0,
    }
}

const LANDING: State = State::Landing { listed: false };
const LISTED: State = State::Landing { listed: true };

fn leaving(chromeless: bool, home: bool) -> State {
    State::Leaving { chromeless, home }
}

#[test]
fn a_create_waits_for_its_answer_until_its_deadline() {
    let waiting = Seen {
        listed: false,
        selected: Selected::Origin,
        ..seen()
    };
    assert_eq!(step(State::Creating, &waiting), Next::Wait);
    let late = Seen {
        waited: CREATE_MAX,
        ..waiting
    };
    assert_eq!(step(State::Creating, &late), Next::Fail);
    // The person picked something else while it was being made.
    let orphaned = Seen {
        orphaned: true,
        ..waiting
    };
    assert_eq!(step(State::Creating, &orphaned), Next::End(Exit::Stay));
}

#[test]
fn a_made_session_lands_when_its_pane_is_on_screen() {
    let unlisted = Seen {
        listed: false,
        selected: Selected::Origin,
        ..seen()
    };
    assert_eq!(step(LANDING, &unlisted), Next::Wait);
    assert_eq!(step(LANDING, &seen()), Next::Listed);
    assert_eq!(step(LISTED, &seen()), Next::Wait);
    let on_screen = Seen {
        screen: Screen::Bare,
        ..seen()
    };
    assert_eq!(step(LISTED, &on_screen), Next::Show);
    assert_eq!(step(LANDING, &on_screen), Next::Show);
}

#[test]
fn a_session_that_never_lands_fails_instead_of_stranding_the_window() {
    // The nested attach exited at once: listed, then gone.
    let gone = Seen {
        listed: false,
        ..seen()
    };
    assert_eq!(step(LISTED, &gone), Next::Fail);
    // Never listed at all, or listed and never shown: the deadline.
    for state in [LANDING, LISTED] {
        let late = Seen {
            listed: state == LISTED,
            waited: LAND_MAX,
            ..seen()
        };
        assert_eq!(step(state, &late), Next::Fail, "{state:?}");
    }
    // The person went somewhere else before it landed: end it, stay there.
    let elsewhere = Seen {
        selected: Selected::Other,
        ..seen()
    };
    assert_eq!(step(LISTED, &elsewhere), Next::End(Exit::Stay));
}

#[test]
fn a_shown_session_ends_however_the_window_leaves_it() {
    let inside = Seen {
        screen: Screen::Bare,
        waited: 600.0,
        ..seen()
    };
    assert_eq!(
        step(State::Shown, &inside),
        Next::Wait,
        "no deadline inside"
    );
    // The terminal UI detached: the session is gone, the window goes back.
    let detached = Seen {
        listed: false,
        ..inside
    };
    assert_eq!(step(State::Shown, &detached), Next::End(Exit::Home));
    // A palette pick, a notification, a link, the session cycle: the
    // connection selects another session, the origin included.
    for selected in [Selected::Other, Selected::Origin] {
        let away = Seen { selected, ..inside };
        assert_eq!(step(State::Shown, &away), Next::End(Exit::Stay));
    }
}

#[test]
fn an_ending_session_is_waited_for_then_the_window_goes_home() {
    let ending = Seen {
        screen: Screen::Bare,
        ..seen()
    };
    assert_eq!(step(leaving(true, true), &ending), Next::Wait);
    // Gone: select the origin, and the trip is over once its pane shows.
    let gone = Seen {
        listed: false,
        screen: Screen::Empty,
        selected: Selected::Nothing,
        ..ending
    };
    assert_eq!(step(leaving(true, true), &gone), Next::GoHome);
    let selected = Seen {
        selected: Selected::Origin,
        ..gone
    };
    assert_eq!(step(leaving(true, true), &selected), Next::Wait);
    let back = Seen {
        screen: Screen::Other,
        ..selected
    };
    assert_eq!(step(leaving(true, true), &back), Next::Done);
}

#[test]
fn an_ending_that_stalls_strands_nothing() {
    // Still listed past the deadline: go home anyway.
    let stuck = Seen {
        screen: Screen::Bare,
        waited: LEAVE_MAX,
        ..seen()
    };
    assert_eq!(step(leaving(true, true), &stuck), Next::GoHome);
    // And if home never shows either, the chrome still comes back.
    let never = Seen {
        waited: LEAVE_MAX + RETURN_MAX,
        ..stuck
    };
    assert_eq!(step(leaving(true, true), &never), Next::Done);
}

#[test]
fn a_person_who_went_elsewhere_is_left_there_with_their_chrome() {
    // Their pane landed while the session is still ending.
    let landed = seen();
    assert_eq!(step(leaving(true, false), &landed), Next::Unveil);
    assert_eq!(step(leaving(false, false), &landed), Next::Wait);
    let gone = Seen {
        listed: false,
        selected: Selected::Other,
        ..landed
    };
    assert_eq!(step(leaving(false, false), &gone), Next::Done);
    assert_eq!(step(leaving(true, false), &gone), Next::Done);
}

#[test]
fn only_a_shown_terminal_ui_takes_the_chrome() {
    let (_client, mut desk) = inside();
    let mut chrome = |state| {
        if let Some(bare) = &mut desk.bare {
            bare.state = state;
        }
        (
            desk.bare_chromeless(),
            desk.bare_shown(),
            desk.bare_waiting(),
        )
    };
    assert_eq!(chrome(State::Creating), (false, false, true));
    assert_eq!(chrome(LANDING), (false, false, true));
    assert_eq!(chrome(State::Shown), (true, true, false));
    assert_eq!(chrome(leaving(true, true)), (true, false, true));
    assert_eq!(chrome(leaving(false, true)), (false, false, true));
    desk.bare = None;
    assert!(!desk.bare_chromeless() && !desk.bare_waiting());
}

#[test]
fn sizes_are_held_for_the_session_being_left() {
    let (_client, mut desk) = inside();
    let (origin, own) = (ResourceId::local(1), ResourceId::local(2));
    let mut held = |state| {
        if let Some(bare) = &mut desk.bare {
            bare.state = state;
        }
        (desk.bare_holds_fit(&origin), desk.bare_holds_fit(&own))
    };
    // Going in, the nested terminal UI is about to size the origin's panes.
    assert_eq!(held(State::Creating), (true, false));
    assert_eq!(held(LISTED), (true, false));
    assert_eq!(held(State::Shown), (false, false));
    // Coming out, a resize of its pane would have it size them all again.
    assert_eq!(held(leaving(true, true)), (true, true));
    desk.bare = None;
    assert!(!desk.bare_holds_fit(&origin));
}
