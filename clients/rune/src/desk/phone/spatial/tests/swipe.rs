//! A sideways thumb pages between this session's tabs one to one, before
//! anything heavier steps over into another session.

use super::fixture::*;
use super::*;
use crate::desk::phone::haptics::Feedback;
use crate::desk::phone::swipe::Beside;
use rune::Runtime;
use rune::TouchPhase::{Ended, Moved, Started};

fn at(rt: &mut Runtime<Desk>, phase: rune::TouchPhase, x: f32, y: f32, clock: f64) {
    rt.touch(9, phase, x, y, clock);
    rt.update(|d, tx| {
        d.poll(clock, tx);
    });
    rt.frame(1.0 / 60.0);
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
    rt.update(|d, tx| {
        d.poll(1.032, tx);
    });
    rt.frame(1.0 / 60.0);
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
    assert_eq!(rt.state.page_target(-1.0), Some(Beside::Tab(1)));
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
