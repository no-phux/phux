//! Application-owned drags survive Rune's automatic long press. Exercise the
//! real touch route, including its runtime clock, not just Desk's hold timer.

use super::*;
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::wire::frame::FrameKind;

#[test]
fn a_hold_keeps_terminal_ownership_when_the_finger_moves_sideways() {
    let (client, mut rt) = fixture(true);
    rt.poll = Some(Desk::poll);
    let (x, y) = swipe_origin(&rt, false);
    touch(&mut rt, Started, x, y);
    rt.frame(0.65);
    touch(&mut rt, Moved, x - 60.0, y);
    assert!(rt.find("phone-minimap").is_none());
    touch(&mut rt, Cancelled, x - 60.0, y);
    assert_eq!(focus(&rt), id(1));
    assert!(rt.state.pointer.menu.is_none());
    no_input(&client);
}

#[test]
fn a_held_arrow_pad_still_sends_each_step_once_and_stops_on_cancel() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.phone.as_mut().unwrap().keyboard = true);
    settle_springs(&mut rt);
    let (x, y) = rt.find("phone-pad").unwrap();
    touch(&mut rt, Started, x, y);
    rt.frame(0.65);
    touch(&mut rt, Moved, x - 32.0, y);
    touch(&mut rt, Moved, x - 32.0, y);
    touch(&mut rt, Cancelled, x - 32.0, y);
    rt.frame(0.65);
    let keys: Vec<_> = outbound(&client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::InputKey { event, .. } => Some(event.key),
            FrameKind::ResizeTerminal { .. } => None,
            other => panic!("pad sent unexpected input: {other:?}"),
        })
        .collect();
    assert_eq!(keys, [PhysicalKey::ArrowLeft; 2]);
    assert_eq!(focus(&rt), id(1));
    assert!(rt.state.pointer.menu.is_none());
    assert!(!rt.touching());
}
