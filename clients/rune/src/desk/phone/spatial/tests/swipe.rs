//! A sideways thumb pages between this session's tabs one to one, before
//! anything heavier steps over into another session.

use super::fixture::*;
use super::*;
use crate::desk::phone::haptics::Feedback;
use crate::desk::phone::swipe::{Across, Beside, CUE, Covered, GIVE_UP, TabAt};
use rune::Runtime;
use rune::TouchPhase::{Ended, Moved, Started};

fn at(rt: &mut Runtime<Desk>, phase: rune::TouchPhase, x: f32, y: f32, clock: f64) {
    rt.touch(9, phase, x, y, clock);
    poll_at(rt, clock);
}

#[test]
fn batched_moves_choose_the_final_tab_position_without_leaving_the_session() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.focus_pane(&id(3)));
    settle_springs(&mut rt);
    let session = rt.state.selected_session_name();
    let stage = geometry(&rt, "phone-spatial-stage").rect;
    let (x, y) = (stage[0] + stage[2] * 0.6, stage[1] + stage[3] * 0.5);
    at(&mut rt, Started, x, y, 1.0);
    rt.touch(9, Moved, x - 20.0, y, 1.016);
    rt.touch(9, Moved, x - 240.0, y, 1.020);
    rt.touch(9, Ended, x - 240.0, y, 1.024);
    poll_at(&mut rt, 1.032);
    poll(&mut rt);
    settle_springs(&mut rt);
    assert_eq!(focus(&rt), id(5));
    assert_eq!(rt.state.selected_session_name(), session);
    no_input(&client);
}

#[test]
fn a_sideways_thumb_pages_to_the_next_tab_one_to_one() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.focus_pane(&id(3)));
    settle_springs(&mut rt);
    let session = rt.state.selected_session_name();
    assert_eq!(
        rt.state.page_target(-1.0),
        Some(Beside::Tab(TabAt::Index(1)))
    );
    let before = rt.state.page_key();
    let stage = geometry(&rt, "phone-spatial-stage").rect;
    let (x, y) = (stage[0] + stage[2] * 0.6, stage[1] + stage[3] * 0.5);
    at(&mut rt, Started, x, y, 1.0);
    at(&mut rt, Moved, x - 60.0, y, 1.016);
    let swipe = &rt.state.phone.as_ref().unwrap().swipe;
    assert_eq!(swipe.page, -60.0, "a tab follows the finger exactly");
    assert!(rt.find("phone-page-peek").is_some(), "names the tab");
    at(&mut rt, Moved, x - 150.0, y, 1.032);
    assert_eq!(
        crate::desk::phone::haptics::Feedback::taken(&mut rt),
        Some(Feedback::Detent)
    );
    at(&mut rt, Ended, x - 150.0, y, 1.3);
    poll(&mut rt);
    settle_springs(&mut rt);
    assert_eq!(focus(&rt), id(5), "on to the next tab");
    assert_eq!(rt.state.selected_session_name(), session, "same session");
    assert_ne!(rt.state.page_key(), before, "a page of its own");
    no_input(&client);
}

#[test]
fn a_rapid_second_drag_takes_over_from_the_last_pages_arrival() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.focus_pane(&id(3)));
    settle_springs(&mut rt);
    let stage = geometry(&rt, "phone-spatial-stage").rect;
    let (x, y) = (stage[0] + stage[2] * 0.6, stage[1] + stage[3] * 0.5);
    rt.touch(9, Started, x, y, 1.0);
    poll_at(&mut rt, 1.0);
    rt.touch(9, Moved, x - 150.0, y, 1.016);
    poll_at(&mut rt, 1.016);
    rt.touch(9, Ended, x - 150.0, y, 1.032);
    rt.frame(1.0 / 60.0);
    assert_eq!(focus(&rt), id(5), "the first tab landed");
    let phone = rt.state.phone.as_ref().unwrap();
    assert_eq!(phone.swipe.arrival, Some(-1.0));
    assert!(phone.follow.arriving(), "its arrival waits for a poll");
    // Deliver the next drag before the poll that settles that arrival.
    rt.update(|d, tx| {
        assert!(d.page_move(-60.0, tx));
        assert!(!d.phone.as_ref().unwrap().follow.arriving());
    });
    poll_at(&mut rt, 1.066);
    let phone = rt.state.phone.as_ref().unwrap();
    assert!(phone.swipe.paging);
    assert_eq!(
        phone.follow.page.get()[0],
        -60.0,
        "the page follows the new finger instead of settling home"
    );
    no_input(&client);
}

#[test]
fn a_page_gesture_under_a_switch_cover_keeps_its_stand_in_and_timeout() {
    let (_client, mut rt) = fixture(true);
    rt.update(|d, _| d.focus_pane(&id(3)));
    settle_springs(&mut rt);
    rt.update(|d, tx| {
        let key = d.page_key();
        let clock = d.clock;
        d.connection.wanted = Some((ResourceId::local(99), std::time::Instant::now()));
        let phone = d.phone.as_mut().unwrap();
        phone.swipe.arrival = Some(-1.0);
        phone.swipe.leaving = Some((key, clock));
        phone.swipe.switch.covered = Some(Covered {
            name: "work".into(),
            since: clock,
            cue: false,
        });
        assert!(!d.page_move(-60.0, tx));
    });
    let swipe = &rt.state.phone.as_ref().unwrap().swipe;
    assert_eq!(swipe.arrival, Some(-1.0));
    assert!(swipe.leaving.is_some());
    assert!(
        swipe
            .switch
            .covered
            .as_ref()
            .is_some_and(|covered| covered.name == "work")
    );
    assert!(!swipe.paging);
    assert_eq!(swipe.page, 0.0);
    rt.update(|d, _| {
        let mut across = Across::new(1.0);
        across.sample(-150.0, 1.016);
        d.page_release(&across, 1.032);
    });
    let swipe = &rt.state.phone.as_ref().unwrap().swipe;
    assert_eq!(swipe.arrival, Some(-1.0));
    assert!(swipe.leaving.is_some());
    assert!(
        swipe
            .switch
            .covered
            .as_ref()
            .is_some_and(|covered| covered.name == "work")
    );
    assert_eq!(
        rt.state.connection.wanted.as_ref().map(|(id, _)| id),
        Some(&ResourceId::local(99))
    );
}

#[test]
fn raising_the_opening_cue_keeps_the_give_up_deadline_armed() {
    let (_client, mut rt) = fixture(true);
    rt.set_system_reduced_motion(true);
    rt.update(|d, tx| {
        let now = tx.clock();
        d.clock = now;
        d.connection.wanted = Some((ResourceId::local(99), std::time::Instant::now()));
        let phone = d.phone.as_mut().unwrap();
        phone.swipe.leaving = None;
        phone.swipe.switch.covered = Some(Covered {
            name: "work".into(),
            since: now - CUE - 0.001,
            cue: false,
        });
        d.land_swipe(tx);
    });
    let phone = rt.state.phone.as_ref().unwrap();
    assert!(
        phone
            .swipe
            .switch
            .covered
            .as_ref()
            .is_some_and(|covered| covered.cue),
        "the cue came due"
    );
    rt.schedule_pending_wakes();
    let now = rt.clock();
    let deadline = rt
        .wake_deadline()
        .expect("the give-up deadline stays armed after the cue appears");
    let expected = now + GIVE_UP - CUE - 0.001;
    assert!(
        (deadline - expected).abs() < 0.01,
        "{deadline} at {now}, expected {expected}"
    );
}
