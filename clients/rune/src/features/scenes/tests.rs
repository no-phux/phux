use super::*;

const fn cut(phase: Phase) -> Phase {
    phase
}

#[test]
fn a_cut_covers_then_switches_then_waits_then_clears() {
    let covering = cut(Phase::Covering { since: 10.0 });
    assert!(matches!(step(covering, false, 10.1), Step::Cover(by) if by > 0.0 && by < 1.0));
    assert!(matches!(step(covering, false, 10.0 + COVER), Step::Switch));
    let held = cut(Phase::Held { since: 20.0 });
    assert!(matches!(step(held, false, 20.5), Step::Wait));
    assert!(
        matches!(step(held, true, 20.0), Step::Wait),
        "never a one-frame hold"
    );
    assert!(matches!(step(held, true, 20.01 + HOLD_MIN), Step::Clear));
    assert!(
        matches!(step(held, false, 20.0 + HOLD_MAX), Step::Clear),
        "a pane that never draws still shows"
    );
    let clearing = cut(Phase::Clearing { since: 30.0 });
    assert!(matches!(step(clearing, true, 30.1), Step::Cover(by) if by > 0.0 && by < 1.0));
    assert!(matches!(step(clearing, true, 30.0 + CLEAR), Step::Done));
}

#[test]
fn nothing_plays_under_reduced_motion_or_for_no_scene() {
    let mut scenes = Scenes::default();
    assert!(!scenes.cover(Some(NONE), true, 0.0));
    assert!(!scenes.cover(Some("no-such-scene"), true, 0.0));
    scenes.still.set(true);
    assert!(!scenes.cover(None, true, 0.0));
    assert!(!scenes.cutting());
    scenes.still.set(false);
    assert!(scenes.cover(None, true, 0.0));
    assert!(scenes.cutting());
}

#[test]
fn every_built_in_scene_is_found_and_named() {
    for (name, source) in BUILT_IN {
        assert!(find(name).is_some(), "{name}");
        assert!(source.contains("fn fs_main"), "{name}");
        // Covered must mean covered: the window changes under it.
        assert!(source.contains("rune_param(0u)"), "{name}");
    }
    assert_eq!(title("crt"), "CRT");
    assert_eq!(title("my-rain"), "My rain");
}

#[test]
fn a_cut_only_makes_the_switch_it_was_begun_for() {
    use crate::desk::bare::Bare;

    // A cut out of a terminal UI that ended itself meanwhile: no going in.
    let mut desk = crate::test_support::window();
    desk.cut_bare(false);
    assert!(desk.bare.is_none());
    // A cut in, when the window is somehow in already: no leaving.
    desk.bare = Some(Bare::test("tui", "work"));
    desk.cut_bare(true);
    assert!(desk.bare_shown());
    desk.cut_bare(false);
    assert!(desk.bare.is_none(), "with no connection, out is just out");
}

#[test]
fn a_terminal_ui_that_leaves_the_screen_by_itself_is_cut_from() {
    use crate::desk::bare::Bare;

    let mut desk = crate::test_support::window();
    let mut rt = crate::test_support::runtime(
        desk_with(&mut desk, Some(Bare::test("tui", "work"))),
        crate::ui::view,
        (900.0, 600.0),
        rune::Env::new(false, 1.0),
    );
    // A poll sees it up; the next sees it gone with no cut playing.
    rt.update(|d, tx| {
        assert!(tick(d, 1.0, tx), "the chrome went: build again");
        assert!(!tick(d, 1.5, tx), "and nothing since");
        assert!(d.features.scenes.was_up);
        d.bare = None;
        assert!(tick(d, 2.0, tx), "the cover begins, already held");
        let phase = d.features.scenes.cut.as_ref().map(|cut| cut.phase);
        assert_eq!(phase, Some(Phase::Held { since: 2.0 }));
        // Still being made is not up: leaving then plays nothing.
        d.features.scenes.cut = None;
        d.bare = Some(Bare::test_creating("tui", "work"));
        assert!(!tick(d, 3.0, tx));
        d.bare = None;
        assert!(!tick(d, 4.0, tx));
        assert!(!d.features.scenes.cutting());
    });
}

/// `desk` with its bare window set, taken out of the reference.
fn desk_with(desk: &mut Desk, bare: Option<crate::desk::bare::Bare>) -> Desk {
    let mut taken = std::mem::replace(desk, crate::test_support::window());
    taken.bare = bare;
    taken
}

/// A window with no connection whose round trip is `bare`, mid-cut in
/// `phase` if any.
fn mid(bare: Option<crate::desk::bare::Bare>, phase: Option<Phase>) -> Desk {
    let mut desk = crate::test_support::window();
    desk.bare = bare;
    if let Some(phase) = phase {
        assert!(desk.features.scenes.begin(None, phase, true, 0.0));
    }
    desk
}

fn phase(desk: &Desk) -> Option<Phase> {
    desk.features.scenes.cut.as_ref().map(|cut| cut.phase)
}

#[test]
fn a_window_inside_the_terminal_ui_with_nothing_happening_asks_for_no_wake() {
    use crate::desk::bare::Bare;

    let mut desk = mid(Some(Bare::test("tui", "work")), None);
    let first = advance(&mut desk, 1.0);
    assert!(first.rebuilt, "the chrome went");
    let wakes = (1..=600)
        .filter_map(|frame| advance(&mut desk, 1.0 + f64::from(frame) / 60.0).wake)
        .count();
    assert_eq!(wakes, 0, "ten idle seconds draw nothing");
    assert_eq!(first.wake, None);
}

#[test]
fn a_held_cover_wakes_when_its_hold_is_over_not_every_frame() {
    use crate::desk::bare::Bare;

    // Inside, covered, and the pane never comes to the fitted size.
    let held = Phase::Held { since: 1.0 };
    let mut desk = mid(Some(Bare::test("tui", "work")), Some(held));
    let (mut clock, mut polls) = (1.0, 0);
    // Polled only when it asked to be, as an idle window is.
    while phase(&desk) == Some(held) {
        let Some(wake) = advance(&mut desk, clock).wake else {
            panic!("a hold has a deadline")
        };
        clock += wake;
        polls += 1;
        assert!(polls < 10, "a wake a frame: {polls} polls by {clock}");
    }
    assert!(clock >= 1.0 + HOLD_MAX, "held to its deadline: {clock}");
    assert!(matches!(phase(&desk), Some(Phase::Clearing { .. })));
    // What it waits for moved: one more look, once the layout has run.
    assert!((held_wake(1.0, false, true, 1.5) - FRAME).abs() < f64::EPSILON);
    assert!((held_wake(1.0, false, false, 1.5) - 1.5).abs() < 1e-9);
    assert!((held_wake(1.0, true, false, 1.0) - HOLD_MIN).abs() < 1e-9);
}

#[test]
fn the_cover_stays_down_for_as_long_as_the_round_trip_waits() {
    use crate::desk::bare::Bare;

    // The create is slow: longer than a hold lasts, shorter than its own
    // deadline.
    let held = Phase::Held { since: 0.0 };
    let mut desk = mid(Some(Bare::test_creating("tui", "work")), Some(held));
    let late = HOLD_MAX + 1.0;
    let tick = advance(&mut desk, late);
    assert_eq!(
        phase(&desk),
        Some(Phase::Held { since: late }),
        "not uncovered mid-way; the hold starts when the wait is over"
    );
    assert!(!tick.rebuilt);
    let Some(wake) = tick.wake else {
        panic!("the round trip has a deadline")
    };
    assert!(wake > 0.5, "woken for the deadline, not a frame: {wake}");
    // The session lands: from here the hold is the pane's to end.
    desk.bare = Some(Bare::test("tui", "work"));
    let _ = advance(&mut desk, late + 0.5);
    assert_eq!(phase(&desk), Some(Phase::Held { since: late }));
    let _ = advance(&mut desk, late + HOLD_MAX);
    assert!(matches!(phase(&desk), Some(Phase::Clearing { .. })));
}

#[test]
fn a_round_trip_the_connection_dropped_under_is_given_up_by_the_scenes_poll() {
    use crate::desk::bare::Bare;

    let mut desk = mid(Some(Bare::test_creating("tui", "work")), None);
    // No attached poll runs its deadlines: this one does.
    desk.set_clock(60.0);
    let tick = advance(&mut desk, 60.0);
    assert!(desk.bare.is_none());
    assert_eq!(tick.wake, None);
}
