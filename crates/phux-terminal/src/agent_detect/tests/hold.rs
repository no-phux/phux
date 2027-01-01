//! What ends a hook report that holds.

use super::*;

/// A screen that no rule knows.
const NOTHING: &str = "Pick one";

/// One whose hook said this.
fn said(state: DetectedState) -> Harness {
    let mut h = occupied("t", 100);
    let report = h.detector.report_hook_state(state, true, h.now);
    assert_eq!(report.map(|edge| edge.state), Some(state));
    h
}

#[test]
fn a_screen_that_says_nothing_does_not_replace_it() {
    for state in [DetectedState::Blocked, DetectedState::Done] {
        let mut h = said(state);
        for _ in 0..20 {
            assert_eq!(h.tick(NOTHING), DetectOutcome::Quiet);
            assert_eq!(h.tick_no_scan(), DetectOutcome::Quiet);
        }
        assert_eq!(h.state(), Some(state));
    }
}

/// As on 1.x.
#[test]
fn one_that_does_not_hold_is_replaced() {
    let mut h = Harness::new().past_grace();
    let report = h
        .detector
        .report_hook_state(DetectedState::Blocked, false, h.now);
    assert_eq!(report.map(|edge| edge.state), Some(DetectedState::Blocked));
    assert_eq!(published(&h.tick(NOTHING)), DetectedState::Idle);
}

#[test]
fn a_known_state_on_the_screen_ends_it() {
    for (screen, state) in [
        ("WORKING", DetectedState::Working),
        ("DONE", DetectedState::Done),
        ("IDLE", DetectedState::Idle),
    ] {
        let mut h = said(DetectedState::Blocked);
        assert_eq!(published(&h.tick(screen)), state);
        h.tick(NOTHING);
        h.now += Duration::from_secs(1);
        h.tick(NOTHING);
        assert_eq!(h.state(), Some(DetectedState::Idle), "{screen}");
    }
}

/// What an agent says beside its screen, and it is often late.
const ASIDE: [(&str, &str); 2] = [("BUSY", ""), ("", "4;3;")];

#[test]
fn a_busy_title_alone_does_not_answer_for_anybody() {
    for (title, progress) in ASIDE {
        let mut h = said(DetectedState::Blocked);
        for _ in 0..20 {
            assert_eq!(h.tick_aside(NOTHING, title, progress), DetectOutcome::Quiet);
            assert_eq!(h.tick_no_scan(), DetectOutcome::Quiet);
        }
        assert_eq!(h.state(), Some(DetectedState::Blocked));
    }
}

/// Its question went away by itself.
#[test]
fn a_title_that_is_busy_again_after_a_while_is_news() {
    for (title, progress) in ASIDE {
        let mut h = said(DetectedState::Blocked);
        assert_eq!(h.tick_aside(NOTHING, title, progress), DetectOutcome::Quiet);
        assert_eq!(h.tick(NOTHING), DetectOutcome::Quiet);
        h.now += Duration::from_secs(3);
        let next = h.tick_aside(NOTHING, title, progress);
        assert_eq!(published(&next), DetectedState::Working);
    }
}

#[test]
fn a_title_that_is_busy_again_at_once_is_late() {
    let mut h = said(DetectedState::Blocked);
    for _ in 0..20 {
        assert_eq!(h.tick(NOTHING), DetectOutcome::Quiet);
        h.now += Duration::from_secs(1);
        assert_eq!(h.tick_aside(NOTHING, "BUSY", ""), DetectOutcome::Quiet);
        h.now += Duration::from_secs(5);
        assert_eq!(h.tick_no_scan(), DetectOutcome::Quiet);
    }
    assert_eq!(h.state(), Some(DetectedState::Blocked));
}

/// The title comes first in the rules, and that screen may be an old one too.
#[test]
fn a_busy_title_hides_what_the_screen_says() {
    let mut h = said(DetectedState::Blocked);
    assert_eq!(h.tick_aside("WORKING", "BUSY", ""), DetectOutcome::Quiet);
    assert_eq!(published(&h.tick("WORKING")), DetectedState::Working);
}

/// Nobody has answered by that, and what is done was not seen.
#[test]
fn an_idle_progress_ends_nothing() {
    for (state, is_clicked) in [
        (DetectedState::Blocked, false),
        (DetectedState::Blocked, true),
        (DetectedState::Done, false),
    ] {
        let mut h = said(state);
        if is_clicked {
            h.detector.maybe_answered();
        }
        for _ in 0..20 {
            assert_eq!(h.tick_aside(NOTHING, "", "4;0;"), DetectOutcome::Quiet);
        }
        assert_eq!(h.state(), Some(state));
    }
}

#[test]
fn after_somebody_typed_a_busy_title_says_that_it_goes_on() {
    let person: fn(&mut Harness) = |h| assert!(h.detector.let_go());
    let program: fn(&mut Harness) = |h| h.detector.maybe_answered();
    for types in [person, program] {
        for (title, progress) in ASIDE {
            let mut h = said(DetectedState::Blocked);
            assert_eq!(h.tick_aside(NOTHING, title, progress), DetectOutcome::Quiet);
            types(&mut h);
            let next = h.tick_aside(NOTHING, title, progress);
            assert_eq!(published(&next), DetectedState::Working);
        }
    }
}

/// It may have typed something else than the answer.
#[test]
fn a_program_that_types_does_not_end_it_by_itself() {
    let mut h = said(DetectedState::Blocked);
    h.detector.maybe_answered();
    assert_eq!(h.tick(NOTHING), DetectOutcome::Quiet);
    assert_eq!(h.state(), Some(DetectedState::Blocked));
}

/// Then a new turn has begun.
#[test]
fn a_busy_title_ends_a_done() {
    let mut h = said(DetectedState::Done);
    assert_eq!(
        published(&h.tick_aside(NOTHING, "BUSY", "")),
        DetectedState::Working
    );
}

#[test]
fn a_person_ends_it() {
    let mut h = said(DetectedState::Blocked);
    assert_eq!(h.tick(NOTHING), DetectOutcome::Quiet);
    assert!(h.detector.let_go());
    assert_eq!(published(&h.tick(NOTHING)), DetectedState::Idle);
    assert!(!h.detector.let_go(), "nothing is held any more");
}

/// So that whoever prompted it hears of the next turn. As on 1.x, one that
/// does not hold says nothing new.
#[test]
fn the_same_again_is_passed_on() {
    let mut h = said(DetectedState::Done);
    let mut again = |holds| {
        h.detector
            .report_hook_state(DetectedState::Done, holds, h.now)
            .map(|report| report.state)
    };
    assert_eq!(again(true), Some(DetectedState::Done));
    assert_eq!(again(false), None);
}

/// `Working` never holds, so an agent that is silent after it comes to rest.
#[test]
fn the_next_hook_ends_it() {
    let mut h = said(DetectedState::Blocked);
    let next = h
        .detector
        .report_hook_state(DetectedState::Working, true, h.now);
    assert_eq!(next.map(|edge| edge.state), Some(DetectedState::Working));
    h.tick(NOTHING);
    h.now += Duration::from_secs(1);
    assert_eq!(published(&h.tick(NOTHING)), DetectedState::Idle);
}

#[test]
fn it_ends_with_the_program() {
    let mut h = said(DetectedState::Blocked);
    h.occupy(Occupancy::Vacant { pgid: 7 });
    let mut last = DetectOutcome::Quiet;
    for _ in 0..VACANT_CONFIRMATIONS {
        last = h.identity_tick();
    }
    assert_eq!(last, DetectOutcome::Retract);
    h.occupy(agent("t", 200));
    h.identity_tick();
    h.now += STARTUP_GRACE;
    assert_eq!(published(&h.tick(NOTHING)), DetectedState::Idle);
}

#[test]
fn it_ends_when_another_agent_takes_its_place() {
    let mut h = said(DetectedState::Blocked);
    h.occupy(agent("u", 200));
    assert_eq!(h.identity_tick(), reidentified("u"));
    h.now += STARTUP_GRACE;
    assert_eq!(published(&h.tick(NOTHING)), DetectedState::Idle);
}

/// One that came too early for anybody holds nothing.
#[test]
fn it_ends_with_the_time_that_it_may_wait_for_an_agent() {
    let mut h = Harness::unidentified();
    let early = h
        .detector
        .report_hook_state(DetectedState::Blocked, true, h.now);
    assert_eq!(early, None);
    h.now += HOOK_IDENTITY_GRACE + Duration::from_millis(1);
    h.launch_agent("t");
    h.actor_tick(NOTHING);
    h.now += STARTUP_GRACE;
    assert_eq!(published(&h.tick(NOTHING)), DetectedState::Idle);
}
