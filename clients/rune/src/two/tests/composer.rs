//! The field for messages, over a block of protocol 2.

use phux_client::blocks::{Became, State};
use phux_protocol::v2::OperationId;

use super::{BUILD, Phone, typed};
use crate::desk::Desk;
use crate::desk::phone::composer::Draft;
use crate::test_support::notice;

/// With the field open, which only a phone's own system has.
fn composing() -> Phone {
    let mut phone = Phone::showing(BUILD);
    phone.rt.update(|desk, _| {
        desk.native = Some(crate::mobile::Platform::test());
        desk.phone.as_mut().unwrap().keyboard = true;
    });
    phone.rt.update(|desk, tx| desk.toggle_composer(tx));
    phone.turn();
    let _ = phone.scene.asked();
    phone
}

fn draft(desk: &Desk) -> &Draft {
    let owner = desk.active_composer().unwrap();
    desk.composer_draft(owner).unwrap()
}

fn writes(phone: &mut Phone, words: &str) {
    phone
        .rt
        .key(crate::keys::plain(rune::Key::Text(words.into())));
    phone.turn();
}

/// Send it. The number of what went out.
fn sends(phone: &mut Phone) -> OperationId {
    phone.tap("phone-compose-send");
    let asked = phone.scene.asked();
    let sent = typed(&asked);
    assert_eq!(sent.len(), 1, "with its Enter, and once");
    let words = b"and the tests";
    let has = sent[0].windows(words.len()).any(|part| part == words);
    assert!(has, "{sent:?}");
    asked.0[0].0
}

#[test]
fn a_draft_goes_out_whole_and_is_gone_once_it_arrived() {
    let mut phone = composing();
    phone.picture("composer");
    writes(&mut phone, "and the tests");
    assert!(
        typed(&phone.scene.asked()).is_empty(),
        "nothing goes by itself"
    );
    phone.picture("composer-draft");
    let operation = sends(&mut phone);
    assert!(draft(&phone.rt.state).sending.is_some());
    phone.scene.became(operation, Became::Done(None));
    phone.turn();
    let draft = draft(&phone.rt.state);
    assert!(draft.sending.is_none() && draft.edit.text.is_empty());
}

#[test]
fn a_draft_that_was_refused_is_kept_and_said() {
    let mut phone = composing();
    writes(&mut phone, "and the tests");
    let operation = sends(&mut phone);
    let ended = Became::NotTaken("it ended".to_owned());
    phone.scene.became(operation, ended);
    phone.turn();
    assert_eq!(draft(&phone.rt.state).edit.text, "and the tests");
    assert_eq!(notice(&phone.rt.state), "Not sent: it ended");
}

#[test]
fn a_draft_stays_with_its_block() {
    let mut phone = composing();
    writes(&mut phone, "and the tests");
    let (work, agent, shell) = (phone.scene.work, phone.scene.agent, phone.scene.shell);
    phone
        .rt
        .update(|desk, _| desk.open_block_of_two(work, agent));
    phone.turn();
    assert!(phone.rt.state.active_composer().is_none());
    phone
        .rt
        .update(|desk, _| desk.open_block_of_two(work, shell));
    phone.turn();
    phone.scene.shows(BUILD, None);
    phone.turn();
    phone.rt.update(|desk, tx| {
        if desk.active_composer().is_none() {
            desk.toggle_composer(tx);
        }
    });
    phone.turn();
    assert_eq!(draft(&phone.rt.state).edit.text, "and the tests");
}

/// Nobody can say then whether it arrived: it is not sent a second time.
#[test]
fn a_draft_whose_fate_is_unknown_is_kept() {
    let mut phone = composing();
    writes(&mut phone, "and the tests");
    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    let operation = sends(&mut phone);
    let unknown = Became::Unknown("the connection broke".to_owned());
    phone.scene.became(operation, unknown);
    phone.turn();
    assert_eq!(draft(&phone.rt.state).edit.text, "and the tests");
    let said = notice(&phone.rt.state);
    assert_eq!(said, "Maybe not sent: the connection broke");
    assert!(typed(&phone.scene.asked()).is_empty());
}

#[test]
fn a_paste_goes_into_the_open_draft() {
    let mut phone = composing();
    let words = "and the tests";
    phone.rt.update(|desk, _| desk.paste_from_host(words));
    phone.turn();
    assert_eq!(draft(&phone.rt.state).edit.text, words);
    assert!(typed(&phone.scene.asked()).is_empty());
}

/// The system asks for the newest number, whatever that was picked for.
#[test]
fn a_picture_that_is_pasted_goes_to_the_block_of_the_draft() {
    let mut phone = composing();
    let shell = phone.rt.state.place_of_two().unwrap();
    let (work, agent) = (phone.scene.work, phone.scene.agent);
    phone.does(|desk| desk.open_block_of_two(work, agent));
    phone.scene.shows(BUILD, None);
    phone.turn();
    phone.does(Desk::ask_file_for_two);
    let first = phone.scene.shell;
    phone.does(|desk| desk.open_block_of_two(work, first));
    phone.scene.shows(BUILD, None);
    phone.turn();
    assert!(phone.rt.state.active_composer().is_some());
    phone.rt.update(|desk, tx| desk.ask_paste_for_two(tx));
    let newest = phone.rt.state.newest_pick().unwrap();
    assert_eq!(phone.rt.state.place_picked_for(newest), Some(shell));
}

#[test]
fn dictated_words_are_sent_to_the_session_they_are_for() {
    let mut phone = composing();
    phone.does(|desk| desk.dictate("release", "and the tests"));
    let sent = typed(&phone.scene.asked());
    assert_eq!(sent.len(), 1, "with its Enter, and once");
    phone.does(|desk| desk.dictate("nowhere", "and the tests"));
    assert!(notice(&phone.rt.state).starts_with("Dictation not sent: there is no session"));
    assert!(typed(&phone.scene.asked()).is_empty());
}
