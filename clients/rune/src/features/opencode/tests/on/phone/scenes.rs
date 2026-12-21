//! The phone OpenCode review frames: the real keyboard-up terminal, the
//! Sessions row and its real search keyboard, the live timeline through the
//! test's fixture lanes, the delayed and refused states, and the same
//! terminal on return. The export branches on the actual row so the same
//! fixture also runs on a build with no phone timeline.

use std::time::Instant;

use phux_protocol::agent_endpoint::{EndpointAnswer, EndpointRefusalCode as Code};
use phux_protocol::wire::frame::CommandValue;
use phux_wire_fixtures::command_value;

use super::*;
use crate::test_support::PHONE;

mod recheck;

/// A small phone, still at 2x: the narrow case the phone's rows must fit.
const SMALL: (f32, f32) = (320.0, 568.0);

/// The largest accessibility content size, for the increased-type frame.
const LARGE_TEXT: &str = "UICTContentSizeCategoryAccessibilityXXXL";

fn phone_stopped(desk: &Desk) -> bool {
    matches!(
        desk.features.opencode.live.seen(&agent()),
        Some(crate::features::opencode::live::Seen::Stopped(_))
    )
}

fn snap_at(rt: &mut Runtime<Desk>, name: &str, size: (f32, f32), what: &str) {
    assert_eq!(rt.viewport(), size, "{name}");
    review::frame(rt, "opencode-phone", name, what);
}

/// The review frames: the real keyboard-up terminal, Sessions (search and
/// drawn keys included), the live timeline through the fixture lanes, the
/// delayed and refused states, and the same terminal on return, at 393x852
/// 2x dark/light and 320x568 / increased type. A build with no OpenCode row
/// exports only the honest Sessions and original terminal.
#[test]
fn phone_opencode_visual_review_frames() {
    let listed = default_journey();
    largest_type_terminal();
    if listed {
        responsive_journeys();
        writing_journey("small-320x568-2x", SMALL, true);
        writing_journey("light-393x852-2x", PHONE, false);
        native_keyboard_inset("small-320x568-2x", SMALL, true, 228.0);
        native_keyboard_inset("light-393x852-2x", PHONE, false, 372.0);
        active_turn();
        looking();
        refused_empty();
        refused_with_history();
    }
}

/// False when the baseline has no row; do not invent a timeline there.
fn default_journey() -> bool {
    let (replica, mut rt) = phone_window(true);
    rt.update(|d, _| d.phone.as_mut().expect("a phone").keyboard = true);
    settle(&mut rt);
    assert!(rt.find("phone-keyboard").is_some());
    assert!(rt.find("phone-back").is_some());
    let terminal = &replica.terminal;
    snap_at(
        &mut rt,
        "terminal-keyboard-up-dark-393x852-2x",
        PHONE,
        "the phone's original terminal, keyboard up, before the lab's row is opened",
    );

    sessions(&mut rt);
    if agent_row(&rt).is_none() {
        baseline(&mut rt, terminal);
        return false;
    }

    search_and_open(&mut rt);
    timeline_history(&mut rt);
    return_to_terminal(&mut rt, terminal, "dark-393x852-2x");
    true
}

fn baseline(rt: &mut Runtime<Desk>, terminal: &ResourceId) {
    snap_at(
        rt,
        "baseline-sessions-dark-393x852-2x",
        PHONE,
        "baseline build with the lab on but no OpenCode row on the phone: the parent terminal is all Sessions lists",
    );
    rt.update(|d, _| d.close_phone_navigation());
    settle(rt);
    assert_eq!(rt.state.shown_resource(), Some(terminal));
    assert!(rt.find("phone-back").is_some());
    snap_at(
        rt,
        "baseline-terminal-dark-393x852-2x",
        PHONE,
        "the original terminal the baseline phone returns to, with its Sessions control",
    );
}

fn search_and_open(rt: &mut Runtime<Desk>) {
    snap_at(
        rt,
        "sessions-dark-393x852-2x",
        PHONE,
        "Sessions with the real OpenCode row under a long session title, dark 393x852 at 2x",
    );
    assert!(
        texts(rt).contains(TITLE),
        "the row is named by the phux topology title: {}",
        texts(rt)
    );
    search(rt, "timeline");
    assert!(
        agent_row(rt).is_some(),
        "the long title still matches the search"
    );
    snap_at(
        rt,
        "sessions-search-keyboard-dark-393x852-2x",
        PHONE,
        "real search focus and the drawn phone keyboard over Sessions",
    );

    let at = agent_row(rt).expect("the filtered row");
    tap(rt, at);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(!rt.state.phone_keyboard_visible());
}

fn timeline_history(rt: &mut Runtime<Desk>) {
    let (_writes, said) = plug(rt);
    session_info(rt, &said);
    transcript(rt, &said);
    assert!(
        rt.find("opencode-phone-header").is_some(),
        "the sticky session header is drawn"
    );
    snap_at(
        rt,
        "timeline-live-dark-393x852-2x",
        PHONE,
        "the phone following the fixture transcript through the test's live lanes, not a remote service",
    );
    assert!(
        rt.scroll_to_top(),
        "the session’s older turns are reachable"
    );
    settle(rt);
    assert!(
        texts(rt).contains("Can another Rune app render an OpenCode session"),
        "the first prompt is visible after scrolling"
    );
    snap_at(
        rt,
        "timeline-history-dark-393x852-2x",
        PHONE,
        "the older turns after scrolling up from the composer and latest response",
    );
}

fn return_to_terminal(rt: &mut Runtime<Desk>, terminal: &ResourceId, tag: &str) {
    let (rect, _) = rt
        .presented("opencode-open-terminal")
        .expect("the parent terminal fallback");
    assert!(rect[3] >= 44.0);
    let at = rt.find("opencode-open-terminal").expect("the fallback");
    tap(rt, at);
    assert_eq!(rt.state.shown_resource(), Some(terminal));
    assert!(rt.state.phone_keyboard_visible());
    assert!(rt.find("phone-back").is_some());
    snap_at(
        rt,
        &format!("terminal-returned-{tag}"),
        PHONE,
        "the same terminal after returning from the timeline, keyboard and Sessions control restored",
    );
}

fn largest_type_terminal() {
    let (replica, mut rt) = phone_window_full(
        endpoint_server(),
        true,
        false,
        &[],
        PHONE,
        true,
        Some(LARGE_TEXT),
    );
    rt.update(Desk::toggle_keyboard);
    settle(&mut rt);
    assert!(rt.find("phone-keyboard").is_some());
    snap_at(
        &mut rt,
        "terminal-keyboard-up-large-text-393x852-2x",
        PHONE,
        "the original terminal with its own keyboard at the largest type size",
    );
    if open_from_sessions(&mut rt) {
        let (_writes, said) = plug(&mut rt);
        transcript(&mut rt, &said);
        assert!(!rt.state.phone_keyboard_visible());
        return_to_terminal(&mut rt, &replica.terminal, "large-text-393x852-2x");
    }
}

fn responsive_journeys() {
    for (tag, size, dark, large) in [
        ("light-393x852-2x", PHONE, false, None),
        ("small-320x568-2x", SMALL, true, None),
        ("large-text-393x852-2x", PHONE, true, Some(LARGE_TEXT)),
    ] {
        let (_replica, mut rt) =
            phone_window_full(endpoint_server(), true, false, &[], size, dark, large);
        sessions(&mut rt);
        assert!(
            agent_row(&rt).is_some(),
            "{tag}: the OpenCode row is listed"
        );
        if large.is_some() {
            assert!(rt.state.type_scale() > 1.0, "{tag}: the type is larger");
            let add = crate::ui::element(&rt, "phone-add");
            assert!(
                add.inert && add.opacity < 0.01,
                "the covered New pane action does not bleed through"
            );
        }
        snap_at(
            &mut rt,
            &format!("sessions-{tag}"),
            size,
            "Sessions with the OpenCode row at this phone size and type scale",
        );
        let at = agent_row(&rt).expect("the row");
        tap(&mut rt, at);
        assert_eq!(rt.state.shown_resource(), Some(&agent()));
        let (_writes, said) = plug(&mut rt);
        super::super::pickers::phone_catalog(&mut rt, &said);
        transcript(&mut rt, &said);
        let header = crate::ui::element(&rt, "opencode-phone-header").rect;
        let scroll = crate::ui::element(&rt, &format!("scroll-{NATIVE}")).rect;
        assert!(
            scroll[1] >= header[1] + header[3] && scroll[3] > 0.0,
            "{tag}: transcript {scroll:?} must start below the header {header:?}"
        );
        snap_at(
            &mut rt,
            &format!("timeline-live-{tag}"),
            size,
            "the live fixture timeline and composer at this phone size and type scale",
        );
        if large.is_some() {
            sessions_at_end(&mut rt);
        }
    }
}

fn sessions_at_end(rt: &mut Runtime<Desk>) {
    sessions(rt);
    rt.update(|_, tx| tx.scroll_to_instant("phone-session-list", 0.0, 10_000.0));
    settle(rt);
    let create = crate::ui::element(rt, "phone-session-new");
    assert_eq!(
        create.visible, create.rect,
        "the end action is fully reachable"
    );
    assert!(
        rt.presented("phone-add").is_none(),
        "no pane strip under a conversation"
    );
    snap_at(
        rt,
        "sessions-scrolled-large-text-393x852-2x",
        PHONE,
        "at the largest type, the same list scrolls to the complete New session action",
    );
}

fn writing_journey(tag: &str, size: (f32, f32), dark: bool) {
    let (_replica, mut rt) =
        phone_window_full(endpoint_server(), true, false, &[], size, dark, None);
    assert!(open_from_sessions(&mut rt));
    let (writes, said) = plug(&mut rt);
    super::super::pickers::phone_catalog(&mut rt, &said);
    transcript(&mut rt, &said);
    let status = crate::ui::element(&rt, "opencode-phone-status").rect;
    let choices = crate::ui::element(&rt, "opencode-phone-choices").rect;
    assert!(
        status[2] > 0.0
            && (status[0] + status[2] <= choices[0] || status[1] + status[3] <= choices[1]),
        "status {status:?} overlaps pickers {choices:?}"
    );
    let prompt = rt.find("prompt").expect("the connected composer");
    tap(&mut rt, prompt);
    rt.paste("Review the notes before the reconnect.\nKeep the session open.");
    settle(&mut rt);
    assert!(rt.state.composer_edit().text.contains('\n'));
    assert!(
        writes.try_recv().is_err(),
        "pasting a draft does not send it"
    );
    snap_at(
        &mut rt,
        &format!("composer-focused-{tag}"),
        size,
        "focused preview composer containing a two-line draft, before pressing Send",
    );

    let trigger = rt.find("model").expect("model chooser");
    tap(&mut rt, trigger);
    assert!(rt.find("picker-drawer").is_some());
    let drawer = crate::ui::element(&rt, "picker-drawer").rect;
    let stage = crate::ui::element(&rt, "phone-stage").rect;
    assert!(
        drawer[1] + drawer[3] <= stage[1] + stage[3] + 1.0,
        "{drawer:?} over keyboard {stage:?}"
    );
    snap_at(
        &mut rt,
        &format!("model-picker-{tag}"),
        size,
        "the model drawer opened over a committed multiline draft",
    );
    read_request(&mut rt, &said);
    assert!(rt.find("picker-drawer").is_none());
    assert!(rt.find("model").is_none());
    assert!(rt.find("prompt").is_none());
    for key in ["perm-deny", "perm-once", "perm-always"] {
        assert_touch_target(&rt, key);
    }
    snap_at(
        &mut rt,
        &format!("permission-{tag}"),
        size,
        "the read request from OpenCode replaces the draft; all three decisions are available",
    );
}

fn active_turn() {
    let (_replica, mut rt) =
        phone_window_full(endpoint_server(), true, false, &[], SMALL, true, None);
    assert!(open_from_sessions(&mut rt));
    let (writes, said) = plug(&mut rt);
    let live = super::super::fixture::transcript(1_700_000_000_000, true);
    said.send(Incoming::Messages {
        session: NATIVE.to_owned(),
        messages: live.messages,
    })
    .unwrap();
    settle(&mut rt);
    assert_touch_target(&rt, "opencode-phone-stop");
    let stop = crate::ui::element(&rt, "opencode-phone-stop").visible;
    let send = crate::ui::element(&rt, "opencode-phone-send").visible;
    assert!(send[0] - (stop[0] + stop[2]) >= phux_design::tokens::SPACE.s2 - 0.5);
    snap_at(
        &mut rt,
        "active-turn-small-320x568-2x",
        SMALL,
        "an active fixture turn with the explicit Stop button inside the compact phone composer",
    );
    let prompt = rt.find("prompt").expect("the follow-up field");
    tap(&mut rt, prompt);
    rt.paste("Check the next result.");
    settle(&mut rt);
    assert!(rt.state.phone_keyboard_visible());
    for key in [
        "opencode-phone-done",
        "opencode-phone-stop",
        "opencode-phone-send",
    ] {
        assert_touch_target(&rt, key);
    }
    assert!(writes.try_recv().is_err(), "the follow-up is still a draft");
    snap_at(
        &mut rt,
        "active-turn-focused-small-320x568-2x",
        SMALL,
        "an active turn while typing a follow-up: Done, Stop and Send clear the keyboard",
    );
}

fn assert_touch_target(rt: &Runtime<Desk>, key: &str) {
    let element = crate::ui::element(rt, key);
    let [_, _, w, h] = element.visible;
    assert!(w >= 44.0 && h >= 44.0, "{key}: visible target {w}×{h}");
    assert!(rt.find(key).is_some(), "{key} accepts a press");
}

fn native_keyboard_inset(tag: &str, size: (f32, f32), dark: bool, overlap: f32) {
    let (_replica, mut rt) =
        phone_window_full(endpoint_server(), true, true, &[], size, dark, None);
    assert!(open_from_sessions(&mut rt));
    let (writes, said) = plug(&mut rt);
    session_info(&mut rt, &said);
    transcript(&mut rt, &said);
    crate::test_support::drive::press(&mut rt, "prompt", rune::TouchPhase::Ended);
    assert!(rt.state.phone_keyboard_visible());
    crate::mobile::keyboard(&mut rt, overlap, overlap);
    for c in "Keep the session open.".chars() {
        rt.update(|d, tx| d.soft(&Soft::Char(c), tx));
    }
    settle(&mut rt);
    assert_eq!(rt.state.composer_edit().text, "Keep the session open.");
    assert!(
        writes.try_recv().is_err(),
        "writing the draft does not send it"
    );
    assert_touch_target(&rt, "opencode-phone-send");
    let send = crate::ui::element(&rt, "opencode-phone-send").visible;
    assert!(send[1] + send[3] <= size.1 - overlap + 0.5);
    assert_touch_target(&rt, "opencode-phone-done");
    assert!(
        rt.find("phone-accessory").is_none(),
        "the OpenCode prompt uses its own Done action rather than a terminal strip"
    );
    snap_at(
        &mut rt,
        &format!("native-composer-inset-{tag}"),
        size,
        "phone stage with native host state and a system-keyboard inset; UIKit is not painted by the fixture",
    );
}

fn looking() {
    let (_replica, mut rt) = phone_window(true);
    assert!(open_from_sessions(&mut rt));
    settle(&mut rt);
    settle(&mut rt);
    assert!(
        texts(&rt).contains("Looking for this session's OpenCode server."),
        "{}",
        texts(&rt)
    );
    snap_at(
        &mut rt,
        "looking-delayed-dark-393x852-2x",
        PHONE,
        "the phone timeline after the look has taken long enough to say so",
    );
}

fn refused_empty() {
    let (replica, mut rt) = phone_window(true);
    assert!(open_from_sessions(&mut rt));
    settle(&mut rt);
    let request = asked(&replica)[0];
    let answer = EndpointAnswer::refused(Code::Stale, "");
    replica
        .client
        .feed(command_value(
            request,
            CommandValue::AgentEndpoint(Box::new(answer)),
        ))
        .expect("the refusal");
    until(&mut rt, phone_stopped);
    assert!(
        texts(&rt).contains("stopped"),
        "the refusal is said: {}",
        texts(&rt)
    );
    snap_at(
        &mut rt,
        "refused-empty-dark-393x852-2x",
        PHONE,
        "a refused endpoint before any transcript: the pane says why and keeps the parent terminal",
    );
}

fn refused_with_history() {
    let (_replica, mut rt) = phone_window(true);
    assert!(open_from_sessions(&mut rt));
    let (_writes, said) = plug(&mut rt);
    session_info(&mut rt, &said);
    transcript(&mut rt, &said);
    rt.update(|d, _| {
        d.features.opencode.live.stop(
            &agent(),
            crate::features::opencode::why::Why::Refused(Code::Stale),
            Instant::now(),
        );
    });
    settle(&mut rt);
    assert!(phone_stopped(&rt.state));
    let words = texts(&rt);
    assert!(
        words.contains("Read-only") && words.contains("stopped"),
        "{words}"
    );
    assert!(!words.contains("Not connected"), "{words}");
    snap_at(
        &mut rt,
        "refused-held-dark-393x852-2x",
        PHONE,
        "a refused endpoint with a held transcript: the timeline stays and says why above it",
    );
}
