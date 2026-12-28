//! Tiles that show a text, and the line under one that converses.

use phux_client::blocks::{Became, Once, State};
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::{OperationId, TELL, Tell};

use super::Phone;
use crate::desk::{Desk, Pending};
use crate::server::pane::Pane;
use crate::server::paper::Paper;
use crate::server::scene::HOST;
use crate::test_support::notice;

mod table;

const OWN: &str = "text/markdown;by=creator";

const CHAT: &str = "\
###### Saturday, 27 December 2026\n\n\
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
            desk.open_block_of_server(work, block);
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
fn a_date_stands_on_a_line_of_its_own() {
    let phone = Phone::reading(|scene| scene.agent, CHAT);
    let all = phone.rt.elements();
    let date = "Saturday, 27 December 2026";
    let date = all.iter().find(|one| one.text.as_deref() == Some(date));
    let [x, y, width, height] = date.unwrap().rect;
    let is_line = |[left, top, wide, high]: [f32; 4]| {
        high <= 1.0 && wide > 100.0 && left >= x + width && top > y && top < y + height
    };
    assert!(all.iter().any(|one| is_line(one.rect)));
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
    let lines: Vec<_> = (0..60).map(|n| format!("> line {n}\n")).collect();
    let long = lines.join("\n**Claude** 14:03\n\n");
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
    let pane = phone.rt.state.server().unwrap().pane.as_ref().unwrap();
    assert!(pane.frame.is_none() && pane.seen().is_none());
}

const PLAN: &str = "\
# Plan\n\n\
[Start](phux:do/start?task=1), or look at [@7](phux://pane/@7) and \
[@9](phux://pane/mini/@9), or at [work](phux://session/work) and \
[gone](phux://session/gone).\n\n\
| Task | State | |\n\
|---|---|---|\n\
| Fix the login test | [failed](phux:as/bad) | [Take](phux:do/take?task=3) |\n\n\
> [Help](phux:do/drop)\n";
const START: &str = "phone-two-do-1:phux:do/start?task=1";
const TAKE: &str = "phone-two-do-1:phux:do/take?task=3";
const TAKE_KEY: &str = "1:phux:do/take?task=3";

impl Phone {
    fn pane(&self) -> &Pane {
        self.rt.state.server().unwrap().pane.as_ref().unwrap()
    }

    /// What was asked of a block since: what for, and with what.
    fn pressed(&self) -> Vec<(OperationId, String, String)> {
        let (once, _) = self.scene.asked();
        let calls = once.into_iter().map(|(operation, once)| match once {
            Once::Call { method, args, .. } => {
                assert_eq!(args.format.as_str(), "application/json");
                (
                    operation,
                    method,
                    String::from_utf8(args.bytes.to_vec()).unwrap(),
                )
            }
            other => panic!("{other:?}"),
        });
        calls.collect()
    }

    /// Follows a link of the creator's own. The number of what is asked.
    fn follows(&mut self, link: &str) -> Option<u32> {
        let marked = format!("{}:{link}", *crate::server::paper::read::MARK);
        let (x, y) = self.rt.find(&marked).unwrap();
        self.clock += 1.0;
        let at = self.clock;
        self.rt.touch(1, rune::TouchPhase::Started, x, y, at);
        self.rt.touch(1, rune::TouchPhase::Ended, x, y, at + 0.05);
        self.turn();
        let said = self.scene.asked().1.into_iter();
        let mut asked = said.filter_map(|message| match message {
            FromClient::Resolve(asked) => Some(asked.request_id),
            _ => None,
        });
        asked.next()
    }
}

#[test]
fn a_button_has_its_own_block_do_it_once() {
    let mut phone = Phone::reading(|scene| scene.board, PLAN);
    phone.picture("paper-plan");
    phone.tap(TAKE);
    let [(operation, method, args)] = phone.pressed().try_into().unwrap();
    assert_eq!((&method[..], &args[..]), ("take", r#"{"task":"3"}"#));
    let why = "Kim has it".to_owned();
    phone.scene.became(operation, Became::NotTaken(why));
    phone.turn();
    assert_eq!(notice(&phone.rt.state), "Not done: Kim has it");

    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    phone.tap(START);
    assert!(phone.pressed().is_empty());
    assert_eq!(notice(&phone.rt.state), "Not done: studio doesn't answer");
}

#[test]
fn a_button_that_just_came_there_is_not_pressed() {
    let mut phone = Phone::reading(|scene| scene.board, PLAN);
    let plan = |phone: &mut Phone, text: &str| {
        phone.scene.writes_text(OWN, text);
        phone.turn();
    };
    let press = |phone: &mut Phone, after: f64| {
        let pane = phone.pane();
        let Some(Paper::Markdown(text)) = &pane.paper else {
            panic!("no text");
        };
        let mut buttons = text.buttons.iter();
        let take = buttons.find(|one| one.key == TAKE_KEY).unwrap().clone();
        let came = pane.lain[TAKE_KEY];
        phone.does(|desk| desk.press_in_paper(&take, came + after));
        phone.pressed().len()
    };
    assert_eq!(press(&mut phone, 0.2), 0);
    assert_eq!(press(&mut phone, 0.4), 1);
    let was = phone.pane().lain[TAKE_KEY];
    plan(&mut phone, &PLAN.replace("# Plan", "# Plan\n\nIt is late."));
    assert!(phone.pane().lain[TAKE_KEY] > was, "it is lower now");
    plan(&mut phone, "# Plan\n");
    assert!(phone.pane().lain.is_empty());
}

#[test]
fn a_link_leads_to_a_block_or_a_session() {
    let mut phone = Phone::reading(|scene| scene.board, PLAN);
    let _ = phone.follows("phux://session/gone");
    assert_eq!(notice(&phone.rt.state), "There is no session gone");

    let asked = phone.follows("phux://pane/@7").unwrap();
    phone.scene.finds(asked, None);
    phone.turn();
    assert_eq!(notice(&phone.rt.state), "There is no pane @7");

    let asked = phone.follows("phux://pane/@7").unwrap();
    let (work, agent) = (phone.scene.work, phone.scene.agent);
    let here = *HOST.as_bytes();
    phone.scene.finds(asked, Some((here, work, agent)));
    phone.turn();
    assert_eq!(phone.shown().1, Some(agent));
}

#[test]
fn a_link_to_a_computer_beyond_is_asked_for_by_its_name() {
    let mut phone = Phone::reading(|scene| scene.board, PLAN);
    let asked = phone.follows("phux://pane/mini/@9").unwrap();
    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    assert_eq!(notice(&phone.rt.state), "studio doesn't answer now");
    let (work, agent) = (phone.scene.work, phone.scene.agent);
    let there = Some(([0xbb; 16], work, agent));
    phone.scene.finds(asked, there);
    phone.turn();
    assert_ne!(phone.shown().1, Some(agent), "nobody waits for it any more");
    phone.scene.comes();
    phone.turn();

    let _mini = phone.goes_behind();
    let block = ("rack".to_owned(), work, agent);
    phone.does(|desk| desk.open_linked_block(block));
    let words = "rack can't be reached from here";
    assert_eq!(notice(&phone.rt.state), words);
}

/// A creator may clear its text and write it again before the phone draws.
#[test]
fn a_button_that_was_gone_between_two_frames_can_be_pressed() {
    let mut phone = Phone::reading(|scene| scene.board, PLAN);
    phone.scene.writes_text(OWN, "# Plan\n");
    phone.scene.writes_text(OWN, PLAN);
    phone.turn();
    phone.turn();
    phone.tap(TAKE);
    assert_eq!(phone.pressed().len(), 1);
}

/// Words of others may end with an address, and a button may follow at once.
#[test]
fn no_address_takes_the_mark_of_a_button_with_it() {
    let text = "Read www\\.evil\\.example\\/[Take](phux:do/take)\n";
    let phone = Phone::reading(|scene| scene.board, text);
    let mark = crate::server::paper::read::MARK.as_str();
    let taken = format!("http://www.evil.example/{mark}0z");
    assert!(phone.rt.find(&taken).is_none(), "{taken}");
}
