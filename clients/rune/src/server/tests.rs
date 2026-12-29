//! What a phone does with a computer over protocol 2, driven through the
//! app's own window.

use phux_client::blocks::{Became, Once, State};
use phux_client_core::blocks::{Activity, AskForm, AskOption};
use phux_core::block::Notices;
use phux_protocol::v2::client::{FromClient, Hold};
use phux_protocol::v2::host::{APPROVALS, AWAY};
use rune::{Runtime, TouchPhase};

use super::scene::{Asked, Scene, choice};
use crate::desk::Desk;
use crate::desk::presence::Live;
use crate::test_support::drive::{settle, tap};
use crate::test_support::{PHONE, app, gpu, snap, window};

const BUILD: &str = "\x1b[2J\x1b[H\x1b[32m$\x1b[0m cargo build --release\r\n   \
    Compiling phux v2.0.0\r\n    \x1b[1;32mFinished\x1b[0m release in 41.2s\r\n\
    \x1b[32m$\x1b[0m ";

mod approvals;
mod away;
mod changes;
mod chat;
mod commands;
mod composer;
mod find;
mod form;
mod given;
mod ground;
mod linked;
mod links;
mod paper;
mod pinch;
mod rename;
mod swipe;
mod switcher;
mod talk;
mod version;
mod writing;

struct Phone {
    rt: Runtime<Desk>,
    scene: Scene,
    clock: f64,
    /// One for all pictures: the letters it has drawn stay in it.
    renderer: rune::render::Renderer,
}

impl Phone {
    /// A phone on a computer that did not answer yet.
    fn new() -> Self {
        let (server, scene) = Scene::new();
        let mut desk = window();
        desk.machines.current = Some("studio".to_owned());
        desk.show_server(server);
        let mut rt = app(desk, PHONE, 2.0);
        rt.on_key = Some(Desk::key);
        rt.set_system_reduced_motion(true);
        let mut phone = Self {
            rt,
            scene,
            clock: 1.0,
            renderer: rune::render::Renderer::new(&gpu().device, rune::render::OFFSCREEN_FORMAT),
        };
        phone.turn();
        phone
    }

    /// On its shell, with `screen` in it.
    fn showing(screen: &str) -> Self {
        let mut phone = Self::new();
        phone.scene.comes();
        phone.turn();
        phone.turn();
        phone.scene.shows(screen, None);
        phone.turn();
        phone
    }

    /// One turn of the app, and the frames after it.
    fn turn(&mut self) {
        self.clock += 1.0;
        let clock = self.clock;
        self.rt.update(|desk, tx| {
            desk.poll(clock, tx);
        });
        settle(&mut self.rt);
    }

    fn tap(&mut self, key: &str) {
        self.clock += 1.0;
        tap(&mut self.rt, key, self.clock);
        self.turn();
    }

    /// A finger from the middle of `key`, by `by`, and off.
    fn drag(&mut self, key: &str, by: [f32; 2]) {
        self.finger(key, by, (1.0, 1.0));
    }

    /// The same, with how long it moves and how long it rests then.
    fn finger(&mut self, key: &str, by: [f32; 2], (moves, rests): (f64, f64)) {
        let (x, y) = self.rt.find(key).unwrap();
        self.clock += 1.0;
        let at = self.clock;
        crate::mobile::touch(&mut self.rt, 1, TouchPhase::Started, x, y, at);
        for step in 1..=10u8 {
            let part = f32::from(step) / 10.0;
            let (x, y) = (x + by[0] * part, y + by[1] * part);
            let at = at + moves * f64::from(step) / 10.0;
            crate::mobile::touch(&mut self.rt, 1, TouchPhase::Moved, x, y, at);
            self.rt.frame(0.0);
        }
        let (x, y) = (x + by[0], y + by[1]);
        let at = at + moves + rests;
        crate::mobile::touch(&mut self.rt, 1, TouchPhase::Ended, x, y, at);
        self.turn();
    }

    fn text(&self) -> String {
        let server = self.rt.state.server().unwrap();
        let frame = server.pane.as_ref().unwrap().frame.as_ref().unwrap();
        frame.text()
    }

    fn has(&self, key: &str) -> bool {
        self.rt.presented(key).is_some()
    }

    fn picture(&mut self, name: &str) {
        let pixels = (786, 1704);
        let rgba = crate::ui::offscreen(gpu(), &mut self.renderer, &mut self.rt, pixels);
        snap::frame("two", name, &self.rt, pixels, &rgba, name);
    }
}

fn typed(asked: &Asked) -> Vec<Vec<u8>> {
    let input = asked.0.iter().filter_map(|(_, once)| match once {
        Once::Input { input, .. } => Some(input.bytes.to_vec()),
        _ => None,
    });
    input.collect()
}

fn type_words(phone: &mut Phone, words: &str) {
    phone.rt.state.ime(&rune::Ime::Commit(words.to_owned()));
    phone.turn();
}

#[test]
fn a_phone_opens_what_was_looked_at_last_at_its_own_size() {
    let mut phone = Phone::new();
    phone.scene.comes();
    phone.turn();
    phone.turn();
    let (_, said) = phone.scene.asked();
    let open = said.iter().find_map(|message| match message {
        FromClient::ViewOpen(open) => Some(open),
        _ => None,
    });
    let size = open.unwrap().size.clone().unwrap();
    assert!(size.width > 30 && size.height > 20, "{size:?}");
}

#[test]
fn a_new_phone_opens_a_session_that_has_something() {
    let mut phone = Phone::new();
    phone.scene.visited = false;
    phone.scene.comes();
    phone.turn();
    let work = phone.scene.work;
    phone
        .rt
        .update(|desk, _| assert_eq!(desk.server().unwrap().session(), Some(work)));
}

#[test]
fn each_connection_hears_once_where_to_say_what_waits() {
    let mut phone = Phone::showing(BUILD);
    let calls = |phone: &mut Phone| {
        phone.rt.update(|desk, _| drop(desk.take_presence()));
        let (_, said) = phone.scene.asked();
        let calls = said.into_iter().filter_map(|message| match message {
            FromClient::BlockCall(call) if call.method != APPROVALS => Some(call.method),
            _ => None,
        });
        calls.collect::<Vec<_>>()
    };
    phone.rt.update(|desk, _| {
        let mut native = crate::mobile::Platform::test();
        let gateway = "https://live.example/live".to_owned();
        let live = Live::new("phone-1".to_owned(), gateway, "0123".to_owned());
        native.live = Some(live);
        desk.native = Some(native);
    });
    assert_eq!(calls(&mut phone), [AWAY]);
    assert!(calls(&mut phone).is_empty(), "told once");
    phone.scene.comes();
    phone.turn();
    assert_eq!(calls(&mut phone), [AWAY], "a new connection hears it again");
}

#[test]
fn what_a_block_shows_is_drawn() {
    let phone = Phone::showing(BUILD);
    assert!(
        phone.text().contains("Finished release"),
        "{}",
        phone.text()
    );
}

#[test]
fn cyber_terminal_is_reachable_from_sessions_and_repaints_the_live_block() {
    let mut phone = Phone::showing(BUILD);
    phone.tap("phone-back");
    phone.tap("phone-action-Settings");
    assert!(phone.rt.state.settings_open);
    let cyber = crate::theme::find("cyber-terminal").unwrap();
    phone.tap("settings-appearance");
    phone.tap("settings-style");
    if rune::popup_menu_supported() {
        assert_eq!(
            phone.rt.popup_menu().unwrap().selected_id(),
            Some("classic")
        );
        phone.rt.resolve_popup(Some("angular")).unwrap();
        phone.turn();
    } else {
        let key = phone
            .rt
            .elements()
            .into_iter()
            .find(|e| {
                e.path.contains("settings-style-menu") && e.label.as_deref() == Some("Angular")
            })
            .and_then(|e| e.key)
            .unwrap();
        phone.tap(&key);
    }
    assert_eq!(phone.rt.state.settings.phone_style.id(), "angular");
    assert_ne!(phone.rt.state.kept_theme(), Some(cyber));
    phone.tap("settings-theme");
    assert!(phone.rt.state.palette_open);
    phone
        .rt
        .key(crate::keys::plain(rune::Key::Text(cyber.name.into())));
    phone.turn();
    phone.tap("palette-row-0");
    assert_eq!(phone.rt.state.kept_theme(), Some(cyber));
    assert_eq!(phone.rt.state.settings.phone_style.id(), "angular");
    let pane = phone.rt.state.server().unwrap().pane.as_ref().unwrap();
    let frame = pane.frame.as_ref().unwrap();
    assert_eq!(
        crate::grid::background(frame),
        crate::theme::color(cyber.background)
    );
    assert_eq!(
        crate::grid::color(frame.colors.palette[2]),
        crate::theme::color(cyber.ansi[2])
    );
    assert!(phone.text().contains("Finished release"));
}

#[test]
fn typing_goes_out_once_and_to_the_block_on_screen() {
    let mut phone = Phone::showing(BUILD);
    let _ = phone.scene.asked();
    type_words(&mut phone, "ls");
    let asked = phone.scene.asked();
    assert_eq!(typed(&asked).len(), 1);
    phone.turn();
    assert_eq!(typed(&phone.scene.asked()).len(), 0);
}

#[test]
fn a_refusal_is_said_in_the_servers_words() {
    let mut phone = Phone::showing(BUILD);
    let _ = phone.scene.asked();
    type_words(&mut phone, "ls");
    let (once, _) = phone.scene.asked();
    let why = "Someone else types here now.".to_owned();
    phone.scene.became(once[0].0, Became::NotSent(why.clone()));
    phone.turn();
    let said = crate::test_support::notice(&phone.rt.state).to_owned();
    assert_eq!(said, format!("Not typed: {why}"));
}

#[test]
fn a_finger_scrolls_back() {
    let lines: Vec<_> = (0..200).map(|n| format!("line {n}")).collect();
    let mut phone = Phone::showing(&lines.join("\r\n"));
    assert!(phone.text().contains("line 199"));
    phone.drag("phone-two-stage", [0.0, 300.0]);
    assert!(!phone.text().contains("line 199"), "{}", phone.text());
    type_words(&mut phone, "x");
    assert!(phone.text().contains("line 199"), "typing goes back down");
}

#[test]
fn a_fling_goes_on_in_a_program_that_takes_the_pointer() {
    let mut phone = Phone::showing("\x1b[?1000h\x1b[?1006hAn agent");
    let _ = phone.scene.asked();
    phone.finger("phone-two-stage", [0.0, 300.0], (0.1, 0.0));
    let _ = phone.scene.asked();
    for turn in 1..=2 {
        phone.turn();
        let asked = typed(&phone.scene.asked());
        assert!(!asked.is_empty(), "turn {turn} after the finger left");
    }
}

#[test]
fn a_finger_that_rests_chooses_words_and_copies_them() {
    let mut phone = Phone::showing("cargo build --locked");
    let (x, y) = phone
        .rt
        .presented("phone-two-stage")
        .map(|(at, _)| (at[0] + 60.0, at[1] + 16.0))
        .unwrap();
    phone.clock += 1.0;
    phone.rt.touch(1, TouchPhase::Started, x, y, phone.clock);
    phone.turn();
    let copied = |phone: &mut Phone| {
        phone
            .rt
            .copy_request
            .take()
            .map(|copy| copy.content().text().to_owned())
    };
    assert_eq!(copied(&mut phone), None, "not before it lifts");
    phone.rt.touch(1, TouchPhase::Ended, x, y, phone.clock);
    phone.turn();
    assert_eq!(copied(&mut phone).as_deref(), Some("build"));
    assert_eq!(crate::test_support::notice(&phone.rt.state), "Copied");
}

#[test]
fn another_computers_size_is_kept_until_it_is_asked_for() {
    let mut phone = Phone::new();
    phone.scene.comes();
    phone.turn();
    phone.turn();
    phone.scene.shows(BUILD, Some((160, 50)));
    phone.turn();
    assert!(phone.has("phone-two-fit"));
    phone.tap("phone-two-fit");
    let (_, said) = phone.scene.asked();
    let claims = said
        .iter()
        .filter(|m| matches!(m, FromClient::SizeClaim(_)));
    assert_eq!(claims.count(), 1);
}

#[test]
fn one_tap_answers_a_question_once() {
    let mut phone = Phone::showing(BUILD);
    phone.scene.asks(choice(false));
    phone.turn();
    let _ = phone.scene.asked();
    phone.tap("phone-inbox");
    let key = format!("inbox-two-{}-publish--run", phone.scene.agent);
    phone.tap(&key);
    phone.tap(&key);
    let (once, _) = phone.scene.asked();
    let answers = once
        .iter()
        .filter(|(_, once)| matches!(once, Once::Answer { .. }));
    assert_eq!(answers.count(), 1);
}

#[test]
fn what_is_muted_waits_for_nobody_and_says_that_it_is() {
    let mut phone = Phone::showing(BUILD);
    let agent = phone.scene.agent;
    phone.scene.asks(choice(false));
    let waits = format!("phone-two-waits-{agent}");
    let row = format!("phone-two-block-row-{agent}");
    for (how, counted, word) in [
        (Notices::On, true, ""),
        (Notices::UnreadOnly, true, "Unread only"),
        (Notices::Off, false, "Muted"),
    ] {
        phone.scene.notices(agent, how);
        phone.turn();
        let server = phone.rt.state.server().unwrap();
        assert_eq!(server.needs_you() == 1, counted, "{how:?}");
        phone.does(Desk::open_phone_sessions);
        assert_eq!(phone.has(&waits), counted, "{how:?}");
        let row = phone
            .rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_ref() == Some(&row));
        let label = row.and_then(|row| row.label).unwrap();
        let before = label.split("The arm64").next().unwrap();
        assert!(before.contains(word), "{how:?}: {label}");
        phone.does(Desk::close_phone_sessions_picked);
    }
}

#[test]
fn a_tap_on_a_choice_answers_also_where_one_can_write() {
    let mut phone = Phone::showing(BUILD);
    phone.scene.asks(AskForm::Choice {
        options: vec![AskOption {
            id: "run".to_owned(),
            label: "Run it".to_owned(),
            note: None,
        }],
        many: false,
        custom: true,
    });
    phone.turn();
    let _ = phone.scene.asked();
    phone.tap("phone-inbox");
    let key = format!("inbox-two-{}-publish--run", phone.scene.agent);
    phone.tap(&key);
    let (once, _) = phone.scene.asked();
    assert!(matches!(once[..], [(_, Once::Answer { .. })]), "{once:?}");
}

#[test]
fn a_block_nobody_can_draw_has_its_card() {
    let mut phone = Phone::showing(BUILD);
    let (session, board) = (phone.scene.work, phone.scene.board);
    phone.scene.says(board, Activity::Working, "3 cards moved");
    phone
        .rt
        .update(|desk, _| desk.open_block_of_server(session, board));
    phone.turn();
    assert!(phone.has("phone-two-card"));
    assert!(!phone.has("phone-two-picture-1"));
}

/// How a set of pictures looks.
#[derive(Clone, Copy)]
struct Look {
    name: &'static str,
    theme: &'static str,
    /// A text size of iOS.
    text: &'static str,
}

const LOOKS: [Look; 3] = [
    Look {
        name: "dark",
        theme: "catppuccin-mocha",
        text: "UICTContentSizeCategoryL",
    },
    Look {
        name: "light",
        theme: "catppuccin-latte",
        text: "UICTContentSizeCategoryL",
    },
    Look {
        name: "largest",
        theme: "catppuccin-mocha",
        text: "UICTContentSizeCategoryAccessibilityXXXL",
    },
];

impl Phone {
    fn looks(&mut self, look: Look) {
        self.rt.update(|desk, _| {
            desk.settings.theme = crate::theme::find(look.theme);
        });
        crate::mobile::set_accessibility(&mut self.rt, false, false, look.text);
        self.turn();
    }

    /// Something the app itself does on a tap.
    fn does(&mut self, act: impl FnOnce(&mut Desk)) {
        self.rt.update(|desk, _| act(desk));
        self.turn();
    }
}

#[test]
fn two_visual_review_frames() {
    for look in LOOKS {
        on_the_way(look);
        in_a_session(look);
        beside_a_desk(look);
    }
}

fn on_the_way(look: Look) {
    let take = |phone: &mut Phone, what: &str| phone.picture(&format!("{}-{what}", look.name));
    let mut phone = Phone::new();
    phone.looks(look);
    take(&mut phone, "looking");
    let why = "This phone was removed. Pair it again.".to_owned();
    phone.scene.goes(State::Refused(why));
    phone.turn();
    take(&mut phone, "refused");
}

fn in_a_session(look: Look) {
    let take = |phone: &mut Phone, what: &str| phone.picture(&format!("{}-{what}", look.name));
    let mut phone = Phone::showing(BUILD);
    phone.looks(look);
    let (session, shell) = (phone.scene.work, phone.scene.shell);
    let (agent, board) = (phone.scene.agent, phone.scene.board);
    phone.scene.says(shell, Activity::Idle, "");
    phone.scene.says(board, Activity::Working, "3 cards moved");
    phone.scene.asks(choice(false));
    phone.turn();
    take(&mut phone, "terminal");
    phone.does(|desk| desk.phone.keyboard = true);
    take(&mut phone, "typing");
    phone.does(|desk| desk.phone.keyboard = false);
    phone.does(Desk::open_phone_sessions);
    take(&mut phone, "sessions");
    phone.does(Desk::close_phone_navigation);
    phone.does(Desk::toggle_inbox);
    take(&mut phone, "question");
    phone.scene.asks(choice(true));
    phone.turn();
    take(&mut phone, "question-several");
    phone.scene.asks(AskForm::Text { multiline: false });
    phone.turn();
    take(&mut phone, "question-text");
    phone.scene.now(agent, |live| live.asks.clear());
    phone.turn();
    take(&mut phone, "inbox-empty");
    phone.does(Desk::close_inbox);
    let why = Some("The network is unreachable.".to_owned());
    phone.scene.goes(State::Looking { why });
    phone.turn();
    take(&mut phone, "coming-back");
    phone.scene.comes();
    phone.does(|desk| desk.open_block_of_server(session, board));
    take(&mut phone, "card");
    phone.does(|desk| desk.open_block_of_server(session, shell));
    phone.scene.shows(BUILD, None);
    let why = "This phone was removed. Pair it again.".to_owned();
    phone.scene.goes(State::Refused(why));
    phone.turn();
    take(&mut phone, "refused-later");
}

fn beside_a_desk(look: Look) {
    let mut phone = Phone::new();
    phone.looks(look);
    phone.scene.comes();
    phone.turn();
    phone.turn();
    phone.scene.shows(BUILD, Some((110, 40)));
    phone.turn();
    phone.picture(&format!("{}-desk-size", look.name));
}

#[test]
fn the_report_is_of_the_screen_that_is_shown() {
    let mut phone = Phone::new();
    let waiting = crate::mobile::report(&phone.rt, 1, "Finished");
    assert_eq!(waiting["protocol"], 2);
    assert_eq!(waiting["connected"], false);
    assert_eq!(waiting["input_ready"], false);
    assert_eq!(
        crate::mobile::take_requests(&mut phone.rt)["attached"],
        false
    );

    let mut phone = Phone::showing(BUILD);
    let shown = crate::mobile::report(&phone.rt, 1, "Finished");
    assert_eq!(shown["connected"], true);
    assert_eq!(shown["input_ready"], true);
    assert_eq!(shown["marker_seen"], true);
    assert_eq!(shown["session"], "release");
    let grid = format!("grid-{}", shown["terminal_id"].as_str().unwrap());
    assert!(phone.rt.find(&grid).is_some(), "{grid}");
    let requests = crate::mobile::take_requests(&mut phone.rt);
    assert_eq!(
        requests["attached"], true,
        "a link from outside can open now"
    );

    phone.scene.goes(State::Refused("not today".to_owned()));
    phone.turn();
    let refused = crate::mobile::report(&phone.rt, 1, "Finished");
    assert_eq!(refused["connected"], false);
    assert_eq!(refused["error"], "not today");
}

/// This phone has the size, and then the connection breaks. Whether it takes
/// it again. `width`: another one that somebody at a desk took meanwhile.
fn takes_the_size_again(width: Option<(u32, u32)>) -> bool {
    let mut phone = Phone::new();
    phone.scene.comes();
    phone.turn();
    phone.turn();
    phone.scene.shows(BUILD, width);
    phone.turn();
    phone.does(|desk| {
        let on = desk.phone.server_mut().unwrap();
        on.server.claim_size(true);
    });
    drop(phone.scene.asked());
    phone.scene.goes(State::Looking { why: None });
    phone.turn();
    phone.scene.comes();
    phone.turn();
    phone.turn();
    phone.scene.shows(BUILD, None);
    phone.turn();
    let (_, said) = phone.scene.asked();
    let takes = |message: &FromClient| matches!(message, FromClient::SizeClaim(claim) if claim.claim == Hold::Take);
    said.iter().any(takes)
}

#[test]
fn a_size_is_taken_again_after_a_break_unless_somebody_took_it() {
    assert!(takes_the_size_again(None));
    assert!(!takes_the_size_again(Some((140, 40))));
}
