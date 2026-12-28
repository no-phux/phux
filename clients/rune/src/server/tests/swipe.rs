//! A finger that goes sideways: the tab beside, and the session past it.

use rune::TouchPhase;

use super::{BUILD, Phone};
use crate::mobile::touch;

const STAGE: &str = "phone-two-stage";
const LEFT: [f32; 2] = [-260.0, 0.0];
const RIGHT: [f32; 2] = [260.0, 0.0];

/// A finger goes over the picture, or over the card of what has none.
fn goes(phone: &mut Phone, by: [f32; 2]) {
    let page = if phone.has(STAGE) {
        STAGE
    } else {
        "phone-two-room"
    };
    phone.finger(page, by, (0.4, 0.0));
    phone.turn();
}

#[test]
fn a_finger_sideways_goes_through_the_blocks_of_a_tab_then_to_the_next_tab() {
    let mut phone = Phone::showing(BUILD);
    let first = phone.shown();
    goes(&mut phone, RIGHT);
    assert_eq!(phone.shown(), first, "nothing lies before the first tab");
    let (work, agent, board) = (phone.scene.work, phone.scene.agent, phone.scene.board);
    goes(&mut phone, LEFT);
    assert_eq!(phone.shown(), (Some(work), Some(agent)));
    goes(&mut phone, LEFT);
    assert_eq!(phone.shown(), (Some(work), Some(board)));
    goes(&mut phone, RIGHT);
    assert_eq!(phone.shown(), (Some(work), Some(agent)), "as it was left");
    goes(&mut phone, RIGHT);
    assert_eq!(phone.shown(), first);
}

#[test]
fn past_the_last_tab_comes_the_next_session() {
    let mut phone = Phone::showing(BUILD);
    let (late, shell) = phone.scene.makes("staging");
    phone.scene.tell();
    phone.turn();
    for _ in 0..3 {
        goes(&mut phone, LEFT);
    }
    assert_eq!(phone.shown(), (Some(late), Some(shell)));
    goes(&mut phone, RIGHT);
    assert_eq!(phone.shown().0, Some(phone.scene.work));
}

#[test]
fn a_small_step_sideways_goes_nowhere() {
    let mut phone = Phone::showing(BUILD);
    let first = phone.shown();
    phone.finger(STAGE, [-60.0, 0.0], (1.0, 1.0));
    phone.turn();
    assert_eq!(phone.shown(), first);
}

#[test]
fn a_wide_picture_moves_to_its_end_before_the_next_tab_comes() {
    let mut phone = Phone::new();
    phone.scene.comes();
    phone.turn();
    phone.turn();
    phone.scene.shows(BUILD, Some((160, 50)));
    phone.turn();
    let first = phone.shown();
    phone.finger(STAGE, LEFT, (1.0, 1.0));
    assert_eq!(phone.shown(), first, "there is more of it that way");
    let more = (0..12).find(|_| {
        phone.finger(STAGE, LEFT, (1.0, 1.0));
        phone.shown() != first
    });
    assert!(more.is_some(), "its end is no wall");
}

#[test]
fn the_page_under_the_finger_shows_where_it_goes() {
    let mut phone = Phone::showing(BUILD);
    let (x, y) = phone.rt.find(STAGE).unwrap();
    touch(&mut phone.rt, 1, TouchPhase::Started, x, y, 50.0);
    for step in 1..=10u8 {
        let x = x - 18.0 * f32::from(step);
        let at = 50.0 + f64::from(step) / 10.0;
        touch(&mut phone.rt, 1, TouchPhase::Moved, x, y, at);
        phone.rt.frame(0.0);
    }
    phone.picture("swiping");
    let name = phone
        .rt
        .state
        .beside_name(&phone.rt.state.server().unwrap().beside(1).unwrap());
    assert_eq!(name.as_deref(), Some("Release review"));
    assert!(phone.has("phone-minimap"));
}

#[test]
fn what_closes_under_the_finger_is_gone_to_no_more() {
    let mut phone = Phone::showing(BUILD);
    let first = phone.shown();
    for block in [phone.scene.agent, phone.scene.board] {
        let next = phone.rt.state.page_target(-1.0).unwrap();
        phone.scene.closes(block);
        phone.turn();
        phone.does(|desk| assert!(desk.go_beside_on_server(&next)));
        assert_eq!(phone.shown(), first);
    }
}
