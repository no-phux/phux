//! An agent for what the person said to Phux.

use phux_client::blocks::{Became, Once, State};
use phux_client_core::blocks::Request;
use phux_core::block::Op;
use phux_protocol::v2::OperationId;

use super::{BUILD, Phone, typed};
use crate::desk::Desk;
use crate::desk::phone::talk::Talk;
use crate::test_support::notice;
use crate::two::scene::Scene;

const TASK: &str = "fix the flaky test, don't skip it";
const FOLDER: &str = "/srv/tennis";

fn to(folder: Option<&str>, words: &str) -> Talk {
    Talk {
        words: words.to_owned(),
        folder: folder.map(str::to_owned),
        ..Talk::default()
    }
}

/// The sessions that were asked for: the name of each, and what is to run in
/// it.
fn starts(scene: &Scene) -> Vec<(OperationId, String, String)> {
    let starts = scene.asked().0.into_iter().filter_map(|(number, once)| {
        let Once::Change(request) = once else {
            return None;
        };
        let Op::SessionCreate { name, .. } = Request::op(&request) else {
            return None;
        };
        Some((number, name.clone(), format!("{request:?}")))
    });
    starts.collect()
}

fn tap_copy(phone: &mut Phone) -> Option<String> {
    let clipboard = rune::clipboard::memory();
    phone.rt.use_clipboard(&clipboard);
    let toast = phone.rt.state.toasts().front().unwrap().id;
    phone.does(|desk| desk.take_offer_of(toast));
    phone.turn();
    clipboard.text().map(|text| text.to_string())
}

#[test]
fn words_said_before_the_computer_answers_start_an_agent_once_it_does() {
    let mut phone = Phone::new();
    phone.does(|desk| desk.talk(to(Some(FOLDER), TASK)));
    assert!(starts(&phone.scene).is_empty());
    phone.scene.comes();
    phone.turn();
    phone.turn();
    let started = starts(&phone.scene);
    let [(_, name, _)] = started.as_slice() else {
        panic!("one session: {started:?}");
    };
    assert_eq!(name, "tennis");
    let menu = phone.rt.state.talk_menu();
    assert_eq!(menu["hosts"][0]["folders"][0], FOLDER, "used last");
    assert_eq!(menu["hosts"][1]["name"], "mini");
    assert!(
        menu["sessions"]
            .as_array()
            .unwrap()
            .contains(&"release".into())
    );
}

#[test]
fn words_for_a_session_wait_for_the_computer_too() {
    let mut phone = Phone::new();
    phone.does(|desk| {
        desk.native = Some(crate::mobile::Platform::test());
        desk.dictate("release", TASK);
    });
    phone.scene.comes();
    phone.turn();
    phone.turn();
    phone.scene.shows(BUILD, None);
    phone.turn();
    phone.turn();
    assert_eq!(typed(&phone.scene.asked()).len(), 1);
}

/// The words are for "release" here, which has no terminal on the screen yet.
fn words_on_their_way() -> Phone {
    let mut phone = Phone::new();
    phone.scene.comes();
    phone.turn();
    phone.does(|desk| {
        desk.native = Some(crate::mobile::Platform::test());
        desk.talk(Talk {
            session: Some("release".to_owned()),
            ..to(None, TASK)
        });
    });
    phone
}

/// A linked computer often has a session of the same name.
#[test]
fn words_never_go_to_a_session_of_that_name_on_another_computer() {
    let mut phone = words_on_their_way();
    let mini = phone.goes_behind();
    phone.turn();
    assert!(typed(&mini.asked()).is_empty());
    assert!(typed(&phone.scene.asked()).is_empty());
    let said = format!("Dictation not sent: you left studio meanwhile. It said: {TASK}");
    assert_eq!(notice(&phone.rt.state), said);
    assert_eq!(tap_copy(&mut phone).as_deref(), Some(TASK));
}

#[test]
fn a_task_for_another_computer_waits_for_words_on_their_way() {
    let mut phone = words_on_their_way();
    phone.does(|desk| desk.talk(to(None, "on mini, add a login")));
    assert!(!phone.rt.state.shows_linked());
    phone.scene.shows(BUILD, None);
    phone.turn();
    phone.turn();
    assert_eq!(typed(&phone.scene.asked()).len(), 1);
    let waits = &phone.rt.state.phone.as_ref().unwrap().dictations;
    assert!(waits.is_empty());
}

#[test]
fn a_second_dictation_does_not_push_out_the_first() {
    let mut phone = words_on_their_way();
    phone.does(|desk| desk.dictate("release", "and the docs"));
    phone.scene.shows(BUILD, None);
    phone.turn();
    phone.turn();
    let sent = typed(&phone.scene.asked());
    let first = sent[0].windows(TASK.len()).any(|at| at == TASK.as_bytes());
    assert!(first && sent.len() == 1, "{sent:?}");
    let owner = phone.rt.state.composer_owner().unwrap();
    let phone = phone.rt.state.phone.as_mut().unwrap();
    let draft = phone.composer.draft_entry(&owner);
    assert_eq!(draft.edit.text, "and the docs", "for the person to send");
}

/// Its sessions can still be read then.
#[test]
fn nothing_is_asked_of_a_computer_that_went_away() {
    let mut phone = Phone::showing(BUILD);
    let _ = phone.scene.asked();
    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    phone.does(|desk| desk.talk(to(None, TASK)));
    phone.does(Desk::words_run_out);
    assert!(starts(&phone.scene).is_empty());
    let said = format!("Agent not started: the computer didn't answer in time. It was for: {TASK}");
    assert_eq!(notice(&phone.rt.state), said);
    phone.scene.comes();
    phone.turn();
    assert!(starts(&phone.scene).is_empty(), "nor later");
}

#[test]
fn a_task_does_not_follow_to_another_paired_computer() {
    let mut phone = Phone::new();
    phone.does(|desk| desk.talk(to(None, TASK)));
    phone.does(|desk| desk.machines.current = Some("office".to_owned()));
    phone.scene.comes();
    phone.turn();
    phone.turn();
    assert!(starts(&phone.scene).is_empty());
    let said = format!("Agent not started: you left studio before it began. It was for: {TASK}");
    assert_eq!(notice(&phone.rt.state), said);
}

#[test]
fn what_is_said_second_waits_for_the_first() {
    let mut phone = Phone::showing(BUILD);
    let _ = phone.scene.asked();
    phone.does(|desk| {
        desk.talk(to(Some(FOLDER), TASK));
        desk.talk(to(Some(FOLDER), "and the docs"));
    });
    let [(first, ..)] = starts(&phone.scene).try_into().unwrap();
    phone.scene.makes("tennis");
    phone.scene.tell();
    phone.scene.became(first, Became::Done(None));
    phone.turn();
    phone.turn();
    let [(_, name, _)] = starts(&phone.scene).try_into().unwrap();
    assert_eq!(name, "tennis-2");
}

#[test]
fn words_that_start_nothing_can_be_copied() {
    let mut phone = Phone::showing(BUILD);
    let _ = phone.scene.asked();
    phone.does(|desk| desk.talk(to(None, TASK)));
    let [(asked, ..)] = starts(&phone.scene).try_into().unwrap();
    let no = Became::NotSent("this device may only look".to_owned());
    phone.scene.became(asked, no);
    phone.turn();
    let said = format!("Not started: this device may only look. It was for: {TASK}");
    assert_eq!(notice(&phone.rt.state), said);
    phone.clock += 3600.0;
    phone.turn();
    phone.picture("talk-refused");
    assert_eq!(notice(&phone.rt.state), said, "it stays");
    assert_eq!(tap_copy(&mut phone).as_deref(), Some(TASK));
}

#[test]
fn an_agent_starts_on_the_computer_it_was_said_for() {
    let mut phone = Phone::showing(BUILD);
    let mini = phone.goes_behind();
    let _ = (phone.scene.asked(), mini.asked());
    phone.does(|desk| desk.talk(to(None, "on mini, add a login")));
    assert_eq!(starts(&mini).len(), 1);
    assert!(starts(&phone.scene).is_empty());

    phone.does(|desk| desk.talk(to(None, "add a login")));
    assert!(phone.rt.state.talk_menu()["host"] == "studio" && !phone.rt.state.shows_linked());
    assert_eq!(starts(&phone.scene).len(), 1);
}

#[test]
fn who_leaves_the_computer_before_it_answers_keeps_the_words() {
    let mut phone = Phone::showing(BUILD);
    let mini = phone.goes_behind();
    // Something is made there already, and its name is not known yet.
    phone.does(|desk| {
        desk.talk(to(None, "on mini, add a login"));
        desk.talk(to(None, "on mini, add a test"));
    });
    assert_eq!(starts(&mini).len(), 1);
    phone.does(|desk| {
        desk.back_to_paired();
    });
    let why = "Agent not started: you left mini before it began. It was for: add a test";
    assert_eq!(notice(&phone.rt.state), why);
}

#[test]
fn a_computer_that_lets_nobody_in_is_no_silence() {
    let mut phone = Phone::new();
    phone
        .scene
        .goes(State::Refused("this phone was removed".to_owned()));
    phone.turn();
    phone.does(|desk| desk.talk(to(None, TASK)));
    let said = notice(&phone.rt.state);
    assert!(
        said.starts_with("Agent not started: this phone was removed"),
        "{said}"
    );
}

/// Little else is drawn anew while the computer is away.
#[test]
fn each_notice_about_words_is_drawn() {
    let mut phone = Phone::new();
    phone.does(|desk| {
        desk.dictate("release", TASK);
        desk.dictate("release", "and the docs");
    });
    for words in [TASK, "and the docs"] {
        phone.rt.update(|desk, _| desk.words_run_out());
        let clock = phone.clock;
        let mut draws = false;
        phone.rt.update(|desk, tx| draws = desk.poll(clock, tx));
        assert!(draws, "{words}");
        assert!(notice(&phone.rt.state).contains(words));
    }
}
