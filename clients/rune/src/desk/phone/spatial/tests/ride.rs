//! The key bar rides the system keyboard through the native host: the
//! layout takes the keyboard's settled edge at once, and the bar is drawn
//! on the keyboard's real edge every frame of its way, up and down, with
//! no view run between.

use super::*;
use rune::Runtime;

const FRAME: f64 = 1.0 / 120.0;
const KEYBOARD: f32 = 336.0;
const STEPS: u8 = 30;
/// Frames a resize's measuring takes to land.
const SETTLED: u8 = 2;

fn bottom(rt: &Runtime<Desk>, key: &str) -> f32 {
    let ([_, y, _, h], _) = rt.presented(key).unwrap_or_else(|| panic!("no {key}"));
    y + h
}

fn edge(rt: &mut Runtime<Desk>, target: f32, presented: f32) {
    crate::mobile::keyboard(rt, target, presented);
    rt.frame(FRAME);
}

/// The native host's phone, typing in the terminal, the keyboard down.
fn typing() -> Runtime<Desk> {
    typing_on().1
}

/// [`typing`], with the client whose outbound queue it fills.
fn typing_on() -> (std::sync::Arc<phux_client_runtime::Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture(true);
    rt.update(|d, tx| {
        d.native = Some(crate::mobile::Platform::test());
        d.phone.as_mut().unwrap().keyboard = true;
        tx.instant();
    });
    settle_springs(&mut rt);
    // These count commits: no debug re-check of a live-only frame.
    rt.check_live_only(false);
    (client, rt)
}

#[test]
fn the_key_bar_rides_the_keyboard_up_and_down_on_its_own_curve() {
    let mut rt = typing();
    let rest = bottom(&rt, "phone-accessory");
    let stage = rt.presented("phone-stage").unwrap().0[3];

    // Up: the terminal takes its final room at once; the bar starts where
    // the keyboard does, under the screen's edge, and rides it up.
    let commits = rt.stats.commits;
    edge(&mut rt, KEYBOARD, 0.0);
    assert_eq!(rt.stats.commits, commits + 1, "the new edge lays out once");
    let shorter = rt.presented("phone-stage").unwrap().0[3];
    assert!(
        (stage - shorter - KEYBOARD).abs() < 1.0,
        "{stage} to {shorter}"
    );
    assert!((bottom(&rt, "phone-accessory") - rest).abs() < 0.5);
    let mut commits = rt.stats.commits;
    for step in 1..=STEPS {
        let drawn = KEYBOARD * f32::from(step) / f32::from(STEPS);
        edge(&mut rt, KEYBOARD, drawn);
        let at = bottom(&rt, "phone-accessory");
        assert!((at - (rest - drawn)).abs() < 0.5, "{at} with {drawn} drawn");
        // The terminal's new room is measured in the first frames, as any
        // resize's is; after that the ride runs no view.
        if step == SETTLED {
            commits = rt.stats.commits;
        }
    }
    assert_eq!(rt.stats.commits, commits, "riding up ran the view");

    // Down: the terminal stops typing as the keyboard goes; the bar stays
    // to ride it out, and leaves once it is down.
    rt.update(|d, tx| {
        d.phone.as_mut().unwrap().keyboard = false;
        tx.instant();
    });
    edge(&mut rt, 0.0, KEYBOARD);
    let grown = rt.presented("phone-stage").unwrap().0[3];
    assert!(
        grown > shorter + KEYBOARD / 2.0,
        "{grown}: the room comes back at once"
    );
    let mut commits = rt.stats.commits;
    for step in (1..STEPS).rev() {
        let drawn = KEYBOARD * f32::from(step) / f32::from(STEPS);
        edge(&mut rt, 0.0, drawn);
        let at = bottom(&rt, "phone-accessory");
        assert!((at - (rest - drawn)).abs() < 0.5, "{at} with {drawn} drawn");
        if step == STEPS - SETTLED {
            commits = rt.stats.commits;
        }
    }
    assert_eq!(rt.stats.commits, commits, "riding down ran the view");
    edge(&mut rt, 0.0, 0.0);
    settle_springs(&mut rt);
    assert!(rt.find("phone-accessory").is_none(), "down, the bar goes");
    let after = rt.presented("phone-stage").unwrap().0[3];
    assert!(
        (after - grown).abs() < 0.5,
        "the bar leaving moved the stage"
    );
}

#[test]
fn the_room_under_the_phone_is_the_settled_keyboard_and_nothing_more() {
    let mut rt = typing();
    let phone = rt.presented("phone").unwrap().0[3];
    edge(&mut rt, KEYBOARD, KEYBOARD);
    let room = rt.presented("phone").unwrap().0[3];
    assert!((phone - room - KEYBOARD).abs() < 0.5, "{phone} to {room}");
    // A host with no keyboard reports none; a nonsense overlap is none.
    edge(&mut rt, -20.0, -20.0);
    assert!((rt.presented("phone").unwrap().0[3] - phone).abs() < 0.5);
}

#[test]
fn a_keyboard_getting_shorter_while_typing_refits_the_terminal_once() {
    use phux_protocol::wire::frame::FrameKind;
    let resizes = |client: &phux_client_runtime::Client| {
        let resize = |frame: &FrameKind| matches!(frame, FrameKind::ResizeTerminal { .. });
        outbound(client)
            .iter()
            .filter(|frame| resize(frame))
            .count()
    };
    let (client, mut rt) = typing_on();
    // The app's poll: the refit's settle runs on it.
    rt.poll = Some(Desk::poll);
    let (tall, short) = (380.0, KEYBOARD);
    edge(&mut rt, tall, tall);
    settle_springs(&mut rt);
    let rest = bottom(&rt, "phone-accessory") + tall;
    let _ = resizes(&client);

    // Emoji to letters: the settled edge drops 44 points while the
    // keyboard stays up. The layout takes it once and the bar rides down
    // in flow; nothing pins it out over the terminal and back.
    let mut commits = rt.stats.commits;
    edge(&mut rt, short, tall);
    assert!(!rt.state.phone.as_ref().unwrap().ride.lowering());
    assert_eq!(rt.stats.commits, commits + 1, "the new edge lays out once");
    let stage = rt.presented("phone-stage").unwrap().0[3];
    for step in (0..STEPS).rev() {
        let drawn = (tall - short).mul_add(f32::from(step) / f32::from(STEPS), short);
        edge(&mut rt, short, drawn);
        let at = bottom(&rt, "phone-accessory");
        assert!((at - (rest - drawn)).abs() < 0.5, "{at} with {drawn} drawn");
        if step == STEPS - SETTLED {
            commits = rt.stats.commits;
        }
    }
    assert_eq!(rt.stats.commits, commits, "landing ran the view");
    settle_springs(&mut rt);
    let after = rt.presented("phone-stage").unwrap().0[3];
    assert!((after - stage).abs() < 0.5, "{stage} to {after}");
    assert!(resizes(&client) <= 1, "the terminal refit more than once");
}
