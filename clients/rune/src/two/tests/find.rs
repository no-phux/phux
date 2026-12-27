//! Looking for words in what a block showed.

use phux_protocol::v2::client::FromClient;

use super::Phone;
use crate::desk::Desk;

/// So many lines, each with its number, and an error in some.
fn output(lines: u32) -> String {
    let line = |n| match n % 40 {
        7 => format!("{n}: Error in main.rs\r\n"),
        _ => format!("{n}: ok\r\n"),
    };
    (0..lines).map(line).collect()
}

fn look_for(phone: &mut Phone, words: &str) {
    phone.tap("phone-find-open");
    let words = rune::Key::Text(words.into());
    phone.rt.key(crate::keys::plain(words));
    phone.turn();
}

fn status(phone: &Phone) -> String {
    phone
        .rt
        .state
        .finding()
        .map_or_else(String::new, |find| find.status)
}

#[test]
fn words_are_found_from_the_newest_line_back() {
    let mut phone = Phone::showing(&output(200));
    drop(phone.scene.asked());
    look_for(&mut phone, "error");
    assert!(super::typed(&phone.scene.asked()).is_empty(), "not typed");
    assert_eq!(status(&phone), "1 of 5");
    assert!(phone.text().contains("167: Error"), "{}", phone.text());
    phone.picture("find");
    phone.tap("phone-find-older");
    assert_eq!(status(&phone), "2 of 5");
    assert!(phone.text().contains("127: Error"), "{}", phone.text());
    phone.tap("phone-find-newer");
    phone.tap("phone-find-newer");
    assert_eq!(status(&phone), "5 of 5", "around the end");
    phone.tap("phone-find-done");
    assert!(!phone.has("phone-find"));
    assert!(phone.text().contains("7: Error"), "it stays where it went");
}

#[test]
fn a_word_that_is_nowhere_is_said() {
    let mut phone = Phone::showing(&output(20));
    look_for(&mut phone, "warning");
    assert_eq!(status(&phone), "no matches");
    phone.picture("find-nothing");
    phone.tap("phone-find-clear");
    assert_eq!(status(&phone), "");
}

/// The first picture of a block has only its newest lines.
#[test]
fn older_lines_are_asked_for_and_searched_when_they_come() {
    let mut phone = Phone::new();
    phone.scene.comes();
    phone.turn();
    phone.turn();
    phone.scene.shows_newest(&output(6));
    phone.turn();
    drop(phone.scene.asked());
    look_for(&mut phone, "error");
    let asked = phone.scene.asked().1;
    let ups = asked.iter().filter(|m| matches!(m, FromClient::ViewUp(_)));
    assert_eq!(ups.count(), 1, "asked for once");
    assert_eq!(status(&phone), "looking further back…");
    phone.scene.draws_again(&output(200));
    phone.turn();
    assert_eq!(status(&phone), "1 of 5");
    assert!(phone.text().contains("167: Error"), "{}", phone.text());
}

#[test]
fn a_mark_stays_on_its_words_while_more_is_written() {
    let mut phone = Phone::showing(&output(200));
    look_for(&mut phone, "error");
    phone.scene.writes("207: Error in lib.rs\r\n");
    phone.turn();
    assert!(phone.text().contains("167: Error"), "{}", phone.text());
    phone.tap("phone-find-newer");
    assert_eq!(status(&phone), "1 of 6");
}

#[test]
fn the_bar_goes_with_its_block() {
    let mut phone = Phone::showing(&output(20));
    look_for(&mut phone, "ok");
    let (work, board) = (phone.scene.work, phone.scene.board);
    phone.rt.update(|desk: &mut Desk, _| {
        let on = desk.phone.as_mut().unwrap().two_mut().unwrap();
        let turn = on.two.show_block(work, board);
        desk.took_turn(turn);
    });
    phone.turn();
    assert!(!phone.has("phone-find"));
    assert!(!phone.rt.state.connection.find_query.focused);
}
