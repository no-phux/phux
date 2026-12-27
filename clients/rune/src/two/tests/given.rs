//! What a person gave goes where they gave it, or they hear that it did not.

use phux_client::blocks::{Became, Once, State};
use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::host::{PUT, Put, read_put};
use phux_protocol::v2::terminal::events_bytes;

use super::super::scene::choice;
use super::{BUILD, Phone, type_words, typed};
use crate::desk::Desk;
use crate::desk::phone::two::Aside;
use crate::test_support::notice;
use crate::two::files::PIECE;

const LINES: &str = "make clean\nmake";
const GONE: &str = "Not pasted: that program is not on the screen any more";

impl Phone {
    /// On its shell, with nothing asked for yet.
    fn ready() -> Self {
        let phone = Self::showing(BUILD);
        drop(phone.scene.asked());
        phone
    }

    fn goes_to(&mut self, block: BlockKey) {
        let work = self.scene.work;
        self.does(|desk| desk.open_block_of_two(work, block));
    }

    fn gave(&self) -> Vec<Vec<u8>> {
        typed(&self.scene.asked())
    }

    fn heard(&self) -> &str {
        notice(&self.rt.state)
    }
}

/// How many computers were left that still owe something.
fn left(phone: &Phone) -> usize {
    let phone = phone.rt.state.phone.as_ref();
    phone.map_or(0, |phone| phone.two.given.left.len())
}

/// A paste of the person's own, which a server takes with its lines.
fn pasted(text: &str) -> Vec<u8> {
    let paste = InputEvent::Paste(PasteEvent {
        trust: PasteTrust::Trusted,
        data: text.as_bytes().to_vec(),
    });
    events_bytes(&[paste]).to_vec()
}

#[test]
fn a_confirmed_paste_goes_to_the_program_it_was_asked_for() {
    let mut phone = Phone::ready();
    let paste = |phone: &mut Phone| {
        phone.does(|desk| desk.paste_into_place(desk.place_of_two().unwrap(), LINES));
        assert!(phone.rt.state.pending.is_some(), "lines are asked about");
    };
    paste(&mut phone);
    phone.does(Desk::confirm_pending);
    assert_eq!(phone.gave(), [pasted(LINES)]);

    paste(&mut phone);
    let board = phone.scene.board;
    phone.goes_to(board);
    phone.does(Desk::confirm_pending);
    assert!(phone.gave().is_empty());
    assert_eq!(phone.heard(), GONE);
}

#[test]
fn a_late_clipboard_goes_to_no_other_program() {
    let mut phone = Phone::ready();
    let asked = |phone: &mut Phone| {
        phone.does(|desk| desk.wait_for_paste(desk.place_of_two()));
    };
    asked(&mut phone);
    phone.does(|desk| desk.paste_from_host("ls"));
    assert_eq!(phone.gave(), [pasted("ls")]);

    asked(&mut phone);
    let board = phone.scene.board;
    phone.goes_to(board);
    phone.does(|desk| desk.paste_from_host("ls"));
    assert!(phone.gave().is_empty());
    assert_eq!(phone.heard(), GONE);
}

#[test]
fn a_question_about_a_paste_ends_with_the_view_it_is_about() {
    let mut phone = Phone::ready();
    phone.does(|desk| desk.paste_into_place(desk.place_of_two().unwrap(), LINES));
    phone.does(|desk| desk.show_old(Aside::Chosen));
    assert!(phone.rt.state.pending.is_none());
}

#[test]
fn a_computer_that_refuses_says_so_to_whoever_types() {
    let mut phone = Phone::ready();
    let why = "This phone was removed. Pair it again.";
    phone.scene.goes(State::Refused(why.to_owned()));
    phone.turn();
    assert!(phone.has("phone-two-pair") && phone.has("phone-two-look"));
    type_words(&mut phone, "ls");
    assert!(phone.gave().is_empty());
    assert_eq!(phone.heard(), format!("Not typed: {why}"));
}

/// The answer that a person gave, on its way.
fn answered() -> (Phone, phux_protocol::v2::OperationId) {
    let mut phone = Phone::ready();
    phone.scene.asks(choice(false));
    phone.turn();
    phone.tap("phone-inbox");
    phone.tap(&format!("inbox-two-{}-publish--run", phone.scene.agent));
    let (once, _) = phone.scene.asked();
    let answer = once
        .iter()
        .find(|(_, once)| matches!(once, Once::Answer { .. }));
    let operation = answer.unwrap().0;
    (phone, operation)
}

#[test]
fn an_answer_that_came_too_late_is_said_also_when_the_question_is_gone() {
    for in_one_turn in [true, false] {
        let (mut phone, operation) = answered();
        let agent = phone.scene.agent;
        phone.scene.now(agent, |live| live.asks.clear());
        if !in_one_turn {
            phone.turn();
        }
        let why = "someone answered first".to_owned();
        phone.scene.became(operation, Became::NotTaken(why));
        phone.turn();
        assert_eq!(phone.heard(), "Not answered: someone answered first");
    }
}

#[test]
fn what_a_computer_owes_is_said_after_it_was_left() {
    let mut phone = Phone::ready();
    type_words(&mut phone, "ls");
    let (once, _) = phone.scene.asked();
    phone.does(Desk::leave_two);
    assert_eq!(left(&phone), 1);
    let why = "the connection broke".to_owned();
    phone.scene.became(once[0].0, Became::Unknown(why));
    phone.turn();
    assert_eq!(
        phone.heard(),
        "Maybe not typed on studio: the connection broke"
    );
    assert_eq!(left(&phone), 0);
}

/// The pieces of a file that were asked for, each with its request.
fn pieces(phone: &Phone) -> Vec<(u32, Put)> {
    let (_, said) = phone.scene.asked();
    let pieces = said.into_iter().filter_map(|message| match message {
        FromClient::BlockCall(call) if call.method == PUT => {
            Some((call.request_id, read_put(&call.args.bytes).unwrap()))
        }
        _ => None,
    });
    pieces.collect()
}

#[test]
fn a_picture_goes_on_after_a_break_and_its_path_to_where_it_was_picked() {
    let mut phone = Phone::ready();
    let place = phone.rt.state.place_of_two().unwrap();
    let data = vec![7; PIECE + 3];
    let sent = (place, data.clone());
    phone.does(|desk| desk.send_file_to_place(sent.0, "png", sent.1));
    let [(number, first)] = pieces(&phone).try_into().unwrap();
    assert_eq!((first.offset, first.sha256), (0, None));
    phone.scene.landed(number, PIECE as u64, None);
    phone.turn();
    let [(_, lost)] = pieces(&phone).try_into().unwrap();

    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    phone.scene.comes();
    phone.turn();
    let [(number, again)] = pieces(&phone).try_into().unwrap();
    assert_eq!(again, lost);
    assert!(again.sha256.is_some());
    let board = phone.scene.board;
    phone.goes_to(board);
    let sending = |phone: &Phone| phone.rt.state.toasts().front().is_some();
    assert!(sending(&phone));
    let whole = data.len() as u64;
    phone.scene.landed(number, whole, Some("/tmp/up/a b.png"));
    phone.turn();
    assert_eq!(phone.gave(), [pasted("'/tmp/up/a b.png' ")]);
    assert!(!sending(&phone), "it is over");
}

#[test]
fn a_file_that_is_refused_says_why() {
    let mut phone = Phone::ready();
    let place = phone.rt.state.place_of_two().unwrap();
    phone.does(|desk| desk.send_file_to_place(place, "png", vec![1]));
    let [(number, _)] = pieces(&phone).try_into().unwrap();
    phone.scene.refuses(number, "this device may only look");
    phone.turn();
    assert_eq!(phone.heard(), "Not sent: this device may only look");
    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    phone.scene.comes();
    phone.turn();
    assert!(pieces(&phone).is_empty());
}

#[test]
fn a_file_for_a_computer_that_stays_away_is_given_up_and_said() {
    let mut phone = Phone::ready();
    let place = phone.rt.state.place_of_two().unwrap();
    for name in ["png", "txt"] {
        let place = place.clone();
        phone.does(|desk| desk.send_file_to_place(place, name, vec![1]));
    }
    phone.scene.goes(State::Looking { why: None });
    phone.does(Desk::leave_two);
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(121);
    for still in [1, 0] {
        phone.does(|desk| {
            let given = &mut desk.phone.as_mut().unwrap().two.given;
            given.left[0].sent_file_at(long_ago);
        });
        let why = "the computer did not come back in time";
        assert_eq!(phone.heard(), format!("Not sent on studio: {why}"));
        assert_eq!(left(&phone), still, "each has a time of its own");
    }
}
