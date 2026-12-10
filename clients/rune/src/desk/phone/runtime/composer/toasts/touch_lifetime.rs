use super::*;
use crate::mobile::{set_active, touch};
use rune_kit::toast_stack::{ToastStackState, ToastTimer};

fn notice(pinned: bool) -> Runtime<Desk> {
    let (_, mut rt) = arrange((320.0, 568.0), false, true);
    rt.update(|d, _| {
        d.say(NoticeKind::Error, WARNING);
        if pinned {
            d.pin_toasts();
        }
    });
    settle_ticks(&mut rt);
    rt
}

fn hold(rt: &mut Runtime<Desk>) -> (f32, f32) {
    let [x, y, w, h] = element(rt, "toast-words").rect;
    let (x, y) = (x + w * 0.5, y + h * 0.75);
    touch(rt, 1, TouchPhase::Started, x, y, 1.0);
    assert!(matches!(
        rt.state.toasts().state(),
        ToastStackState::Held { .. }
    ));
    (x, y)
}

#[test]
fn notice_lift_uses_time_between_frames() {
    let mut rt = notice(false);
    let due = rt.state.toasts().next_due().unwrap();
    // Advance only Rune's clock, as wall time does between native frames.
    rt.clock += 1.0;
    let left = due - rt.clock;
    let (x, y) = hold(&mut rt);
    let timer = rt.state.toasts().front().unwrap().timer;
    assert!(matches!(timer, ToastTimer::Paused { left: saved } if (saved - left).abs() < 1e-3));

    rt.clock += 30.0;
    touch(&mut rt, 1, TouchPhase::Ended, x, y, 31.0);
    let due = rt.state.toasts().next_due().unwrap();
    assert!((due - rt.clock - left).abs() < 1e-3);
    settle_ticks(&mut rt);
    assert!(rt.state.toasts().front().is_some());
}

#[test]
fn removing_the_last_pinned_notice_mid_hold_does_not_pin_the_next_one() {
    let mut rt = notice(true);
    let (x, y) = hold(&mut rt);
    rt.update(|d, _| d.clear_notices());
    touch(&mut rt, 1, TouchPhase::Cancelled, x, y, 1.1);
    assert!(!rt.state.toasts().pinned());
    rt.update(|d, _| d.say(NoticeKind::Info, "Copied"));
    assert!(rt.state.toasts().next_due().is_some());
}

#[test]
fn a_sheet_covering_notice_words_does_not_hold_the_timer() {
    let mut rt = notice(false);
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    let [x, y, w, h] = element(&rt, "toast-words").rect;
    let (x, y) = (x + w * 0.5, y + h * 0.75);
    assert!(rt.contains("toast-words", x, y), "covered, not unmounted");
    let hit = rt.element_at(x, y).unwrap();
    assert_ne!(rt.element_at_in("toast-words", x, y).as_ref(), Some(&hit));
    touch(&mut rt, 1, TouchPhase::Started, x, y, 1.0);
    assert!(rt.state.toasts().next_due().is_some());
    touch(&mut rt, 1, TouchPhase::Cancelled, x, y, 1.1);
}

#[test]
fn background_cancels_the_hold_but_preserves_an_explicit_pin() {
    for pinned in [false, true] {
        let mut rt = notice(pinned);
        hold(&mut rt);
        let ToastTimer::Paused { left } = rt.state.toasts().front().unwrap().timer else {
            panic!("touch should pause the timer");
        };
        set_active(&mut rt, false);
        assert!(rt.state.toasts().next_due().is_none());
        rt.clock += 30.0;
        set_active(&mut rt, true);
        assert_eq!(rt.state.toasts().pinned(), pinned);
        let due = rt.state.toasts().next_due();
        if pinned {
            assert!(due.is_none());
        } else {
            assert!((due.unwrap() - rt.clock - left).abs() < 1e-3);
        }
    }
}

#[test]
fn tapping_pinned_notice_words_still_unpins_it() {
    let mut rt = notice(true);
    let (x, y) = hold(&mut rt);
    touch(&mut rt, 1, TouchPhase::Ended, x, y, 1.05);
    settle_ticks(&mut rt);
    assert!(!rt.state.toasts().pinned());
    assert!(rt.state.toasts().next_due().is_some());
}
