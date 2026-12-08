//! The arrow pad through the native host's touch path: travel sends
//! arrows, a finger resting out from where it landed repeats them, a lift
//! stops them, and each batch ticks.

use super::*;
use crate::desk::phone::haptics::Feedback;
use phux_client_runtime::Client;
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::wire::frame::FrameKind;
use rune::Runtime;

const FRAME: f64 = 1.0 / 120.0;

fn arrows(client: &Client) -> Vec<PhysicalKey> {
    outbound(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::InputKey { event, .. } => Some(event.key),
            _ => None,
        })
        .collect()
}

#[test]
fn a_finger_resting_out_on_the_pad_repeats_its_arrow_until_it_lifts() {
    let (client, mut rt) = fixture(true);
    rt.poll = Some(Desk::poll);
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = true);
    settle_springs(&mut rt);
    let (x, y) = rt.find("phone-pad").unwrap();
    let _ = arrows(&client);
    let _ = rt.take_haptics();
    let mut seconds = 10.0;
    let mut finger = |rt: &mut Runtime<Desk>, phase, dx: f32| {
        seconds += FRAME;
        crate::mobile::touch(rt, 1, phase, x + dx, y, seconds);
        rt.frame(FRAME);
    };
    finger(&mut rt, Started, 0.0);
    // 40 points right at 120 points a second: two steps, unaccelerated.
    for dx in 1..=40 {
        finger(&mut rt, Moved, dx as f32);
    }
    assert_eq!(arrows(&client), [PhysicalKey::ArrowRight; 2]);
    assert_eq!(Feedback::taken(&mut rt), Some(Feedback::Step));
    // Resting there: after a moment the arrow repeats.
    for _ in 0..120 {
        rt.frame(FRAME);
    }
    let repeated = arrows(&client);
    assert!(repeated.len() >= 6, "{repeated:?}");
    assert!(repeated.iter().all(|key| *key == PhysicalKey::ArrowRight));
    assert_eq!(Feedback::taken(&mut rt), Some(Feedback::Step));
    // A lift stops it in the same frame.
    finger(&mut rt, Ended, 40.0);
    let _ = arrows(&client);
    for _ in 0..60 {
        rt.frame(FRAME);
    }
    assert_eq!(arrows(&client), []);
    assert!(!rt.touching());
}

#[test]
fn a_repeat_keeps_coming_through_a_resting_finger_s_jitter() {
    let (client, mut rt) = fixture(true);
    // No poll: every repeat that comes due reaches a move first, as one
    // does whenever the host hands a touch over before the frame's poll.
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = true);
    settle_springs(&mut rt);
    let (x, y) = rt.find("phone-pad").unwrap();
    let mut seconds = 10.0;
    let mut finger = |rt: &mut Runtime<Desk>, phase, dx: f32| {
        seconds += FRAME;
        crate::mobile::touch(rt, 1, phase, x + dx, y, seconds);
        rt.frame(FRAME);
    };
    finger(&mut rt, Started, 0.0);
    for dx in 1..=40 {
        finger(&mut rt, Moved, dx as f32);
    }
    let _ = arrows(&client);
    // A real finger never holds still: it reports a fraction of a point
    // of travel every frame it rests. The repeat still comes, both while
    // it waits to start and once it runs.
    for frame in 0..120u8 {
        finger(&mut rt, Moved, 40.0 + f32::from(frame % 2) * 0.4);
    }
    let held = arrows(&client);
    assert!(held.len() >= 6, "{held:?}");
    // Steered further out, a move every frame: faster, none of it lost.
    for frame in 0..60u8 {
        finger(&mut rt, Moved, 100.0 + f32::from(frame % 2) * 0.4);
    }
    let fast = arrows(&client);
    assert!(fast.len() >= 13, "{fast:?} at the full rate");
    assert!(fast.iter().all(|key| *key == PhysicalKey::ArrowRight));
    finger(&mut rt, Ended, 100.0);
}

#[test]
fn a_latch_ticks_as_it_toggles() {
    let (_, mut rt) = fixture(true);
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = true);
    settle_springs(&mut rt);
    let _ = rt.take_haptics();
    tap(&mut rt, "phone-latch-Control", 0.1);
    assert!(rt.state.phone.as_ref().unwrap().ctrl);
    assert_eq!(Feedback::taken(&mut rt), Some(Feedback::Step));
}
