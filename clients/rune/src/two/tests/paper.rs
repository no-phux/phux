//! Tiles that show a text, and the line under one that converses.

use phux_client::blocks::{Became, Once, State};
use phux_protocol::v2::{OperationId, TELL, Tell};

use super::Phone;
use crate::desk::{Desk, Pending};
use crate::test_support::notice;

const OWN: &str = "text/markdown;by=creator";

const CHAT: &str = "\
### Saturday, 27 December 2026\n\n\
**[Pat Hall](phux:who/owner)** 14:02\n\n\
> Is the arm64 build ready?\n\n\
**Claude** 14:03\n\n\
> Yes. It passed on both machines.\n\
>\n\
> See https://ci.example/runs/7 for the log.\n\n";

const BOARD: &str = "\
# Sprint 12\n\n\
Two are [failed](phux:as/bad), and **one** waits.\n\n\
- [x] Cut the build\n\
- [ ] Ask [Kim](phux:who/credential/kim) about the signing key\n\n\
| Task | Who | State | Branch | Since |\n\
|---|---|---|---|---:|\n\
| Fix the login test | Claude | [working](phux:as/busy) | fix/login-clock | 14:02 |\n\
| Publish the phone update | Pat Hall | waits | release/phone | 13:40 |\n\n\
![A plan of the week](https://tracker.example/pixel.png)\n\n\
```rust\nlet clock = std::time::Instant::now(); // a long line that does not fit on a phone\n```\n\n\
1. One\n2. Two <b>bold</b>\n";

impl Phone {
    /// On a block that shows a text.
    fn reading(block: impl Fn(&super::Scene) -> phux_core::block::BlockKey, text: &str) -> Self {
        let mut phone = Self::new();
        phone.scene.comes();
        phone.turn();
        phone.turn();
        let (work, block) = (phone.scene.work, block(&phone.scene));
        phone.rt.update(|desk, _| {
            desk.native = Some(crate::mobile::Platform::test());
            desk.open_block_of_two(work, block);
        });
        phone.turn();
        phone.scene.shows_text(OWN, text);
        phone.turn();
        let _ = phone.scene.asked();
        phone
    }

    fn words(&self) -> String {
        let all = self.rt.elements().into_iter();
        all.filter_map(|one| one.text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// What was told to a block since, with the name of each.
    fn told(&self) -> Vec<(OperationId, String)> {
        let (once, _) = self.scene.asked();
        let tells = once.into_iter().map(|(operation, once)| match once {
            Once::Call { method, args, .. } => {
                assert_eq!((method.as_str(), args.format.as_str()), (TELL, TELL));
                let tell: Tell = serde_json::from_slice(&args.bytes).unwrap();
                (operation, tell.text)
            }
            other => panic!("{other:?}"),
        });
        tells.collect()
    }

    fn writes_on_line(&mut self, words: &str) {
        self.tap("phone-composer-field");
        self.rt
            .key(crate::keys::plain(rune::Key::Text(words.into())));
        self.turn();
    }

    fn line(&self) -> &str {
        let desk = &self.rt.state;
        let owner = desk.active_composer().unwrap();
        &desk.composer_draft(owner).unwrap().edit.text
    }
}

#[test]
fn a_board_is_read_and_nothing_is_written_to_it() {
    let mut phone = Phone::reading(|scene| scene.board, BOARD);
    phone.picture("paper-board");
    let words = phone.words();
    for has in [
        "Sprint 12",
        "Fix the login test",
        "A plan of the week",
        "<b>bold</b>",
    ] {
        assert!(words.contains(has), "{has} is not in {words}");
    }
    assert!(!words.contains("can't draw"), "{words}");
    assert!(phone.rt.state.composer_owner().is_none());
    for own in ["phux:as/bad", "phux:who/credential/kim"] {
        assert!(phone.rt.find(own).is_none(), "{own} is a word");
    }
}

#[test]
fn a_chat_is_read_and_told_something_once() {
    let mut phone = Phone::reading(|scene| scene.agent, CHAT);
    phone.picture("paper-chat");
    let words = phone.words();
    assert!(words.contains("you 14:02"), "the owner reads it: {words}");
    assert!(words.contains("Is the arm64 build ready?"));
    assert!(phone.has("phone-composer"), "there is a line to write on");
    phone.writes_on_line("Ship it");
    phone.picture("paper-chat-line");

    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    assert!(phone.has("phone-composer"), "it stays while nobody answers");
    phone.tap("phone-compose-send");
    let [(operation, text)] = phone.told().try_into().unwrap();
    assert_eq!(text, "Ship it");
    phone.scene.comes();
    phone.turn();
    assert!(phone.told().is_empty(), "it is sent by its first name");
    phone.scene.became(operation, Became::Done(None));
    phone.turn();
    assert_eq!(phone.line(), "");
}

#[test]
fn what_a_chat_refuses_is_on_the_line_again() {
    let mut phone = Phone::reading(|scene| scene.agent, CHAT);
    phone.writes_on_line("One\nand two");
    phone.tap("phone-compose-send");
    let [(operation, text)] = phone.told().try_into().unwrap();
    assert_eq!(text, "One\nand two", "nobody is asked about its lines");
    let why = "you may only look here".to_owned();
    phone.scene.became(operation, Became::NotTaken(why));
    phone.turn();
    assert_eq!(phone.line(), "One\nand two");
    assert_eq!(notice(&phone.rt.state), "Not sent: you may only look here");
    phone.tap("phone-compose-send");
    let [(retry, text)] = phone.told().try_into().unwrap();
    assert_ne!(retry, operation);
    assert_eq!(text, "One\nand two");
    phone.scene.became(retry, Became::Done(None));
    phone.turn();
    assert_eq!(phone.line(), "");
}

#[test]
fn keys_do_nothing_to_a_board() {
    let mut phone = Phone::reading(|scene| scene.board, BOARD);
    super::type_words(&mut phone, "Go");
    assert!(phone.told().is_empty());
}

#[test]
fn a_link_shows_where_it_leads_before_it_is_opened() {
    let mut phone = Phone::reading(|scene| scene.agent, CHAT);
    phone.does(|desk| desk.asks_to_visit("phux:do/drop"));
    assert!(phone.rt.state.pending.is_none());
    let (x, y) = phone.rt.find("https://ci.example/runs/7").unwrap();
    phone.clock += 1.0;
    let at = phone.clock;
    phone.rt.touch(1, rune::TouchPhase::Started, x, y, at);
    phone.rt.touch(1, rune::TouchPhase::Ended, x, y, at + 0.05);
    phone.turn();
    assert!(matches!(phone.rt.state.pending, Some(Pending::Visit(_))));
    assert!(phone.has("open-url-site"));
    phone.picture("paper-link");
    assert!(phone.rt.take_url_requests().is_empty());
    phone.rt.update(Desk::confirm_pending_tx);
    assert_eq!(phone.rt.take_url_requests(), ["https://ci.example/runs/7"]);
    assert!(phone.rt.state.pending.is_none());
}

/// New lines are followed at the end, and nobody who reads further up is moved.
#[test]
fn a_chat_stays_where_the_person_reads() {
    let long: String = (0..60)
        .map(|n| format!("**Claude** 14:03\n\n> line {n}\n\n"))
        .collect();
    let mut phone = Phone::reading(|scene| scene.agent, &long);
    assert!(phone.words().contains("line 59"), "it begins at its end");
    let more = format!("{long}> line 60\n");
    phone.scene.writes_text(OWN, &more);
    phone.turn();
    assert!(phone.words().contains("line 60"));
    let key = format!("phone-two-paper-{}", phone.scene.agent);
    phone.drag(&key, [0.0, 400.0]);
    let place = |phone: &Phone| phone.rt.find("line 50");
    let was = place(&phone);
    phone
        .scene
        .writes_text(OWN, &format!("{more}\n> line 61\n"));
    phone.turn();
    assert_eq!(place(&phone), was);
}

#[test]
fn a_new_view_replaces_the_previous_format() {
    let mut phone = Phone::reading(|scene| scene.board, BOARD);
    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    phone.scene.comes();
    phone.turn();
    phone.scene.shows("new screen", None);
    phone.turn();
    assert!(phone.text().contains("new screen"));
    assert!(!phone.words().contains("Fix the login test"));

    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    phone.scene.comes();
    phone.turn();
    phone.scene.shows_text(OWN, BOARD);
    phone.turn();
    assert!(phone.words().contains("Fix the login test"));
    let pane = phone.rt.state.two().unwrap().pane.as_ref().unwrap();
    assert!(pane.frame.is_none() && pane.seen().is_none());
}
