use super::*;
use crate::desk::NoticeKind;
use crate::test_support::drive::within;

mod touch_lifetime;

const WARNING: &str = "Draft kept. Check the pane before sending again. \
    Read the complete result before repeating a command; an uncertain reply \
    does not prove that the command failed. End of notice.";

fn arrange(size: (f32, f32), light: bool, large: bool) -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = phone(size, light);
    rt.update(|d, _| {
        d.set_accessibility(
            true,
            if large {
                "UICTContentSizeCategoryAccessibilityXXXL"
            } else {
                "UICTContentSizeCategoryL"
            },
        );
    });
    press_host_button(&mut rt, "phone-compose");
    write(
        &mut Bridge::default(),
        &mut rt,
        "Check the failing test, then explain what changed. 🦊",
    );
    (client, rt)
}

fn complete(rt: &Runtime<Desk>, key: &str) {
    let target = element(rt, key);
    assert!(
        target.rect[2] >= 44.0 && target.rect[3] >= 44.0,
        "{target:?}"
    );
    assert!(within(target.rect, target.visible), "clipped {target:?}");
    assert!(
        within(target.rect, element(rt, "phone-stage").rect),
        "{target:?}"
    );
}

fn no_terminal_input(client: &Client) {
    for bytes in client.take_outbound() {
        assert!(
            !matches!(
                FrameKind::decode(&bytes).unwrap().0,
                FrameKind::InputKey { .. }
                    | FrameKind::InputPaste { .. }
                    | FrameKind::InputMouse { .. }
                    | FrameKind::Command {
                        command: Command::ApplyInput { .. },
                        ..
                    }
            ),
            "notice interaction cannot submit terminal input"
        );
    }
}

#[test]
fn a_tall_phone_notice_moves_only_within_the_stage_inset() {
    use crate::test_support::drive::{run_frames, settle};

    for reduced in [false, true] {
        let (_client, mut rt) = arrange((320.0, 568.0), false, true);
        rt.set_system_reduced_motion(reduced);
        settle(&mut rt);
        rt.update(|d, _| d.say(NoticeKind::Error, WARNING));
        run_frames(&mut rt, 1);
        let first = rt.presented("toast").unwrap().0;
        settle(&mut rt);
        let rest = rt.presented("toast").unwrap().0;
        let travel = rest[1] - first[1];
        if reduced {
            assert_eq!(first, rest);
        } else {
            assert!(
                travel > 0.0 && travel <= phux_design::tokens::SPACE.s3,
                "{travel}"
            );
        }
    }
}

#[test]
fn phone_toasts_keep_long_messages_and_complete_actions_inside_the_stage() {
    for size in [
        (320.0, 340.0),
        (393.0, 480.0),
        (320.0, 568.0),
        (393.0, 852.0),
    ] {
        for large in [false, true] {
            for light in [false, true] {
                check_layout(size, light, large);
            }
        }
    }
}

#[test]
fn composer_growth_keeps_a_whole_dismiss_target_at_ax5() {
    let (_client, mut rt) = arrange((320.0, 340.0), false, true);
    let mut bridge = Bridge::default();
    let short = element(&rt, "phone-composer").rect[3];
    write(&mut bridge, &mut rt, "one\ntwo\nthree\nfour\nfive");
    let full = element(&rt, "phone-composer").rect[3];
    assert!(full > short);
    let send = element(&rt, "phone-compose-send").rect;
    let multiline = "one\ntwo\nthree\nfour\nfive\nsix";
    write(&mut bridge, &mut rt, multiline);
    assert!((element(&rt, "phone-composer").rect[3] - full).abs() <= 1.0);
    assert_eq!(element(&rt, "phone-compose-send").rect, send);

    rt.update(|d, _| d.say(NoticeKind::Error, WARNING));
    settle_ticks(&mut rt);
    complete(&rt, "toast-close");
    assert_eq!(bridge.snapshot(&rt).text, multiline);
}

fn check_layout(size: (f32, f32), light: bool, large: bool) {
    let (client, mut rt) = arrange(size, light, large);
    let stage = element(&rt, "phone-stage").rect;
    let composer = element(&rt, "phone-composer").rect;
    for kind in [NoticeKind::Info, NoticeKind::Error, NoticeKind::Tip] {
        rt.update(|d, _| {
            d.clear_notices();
            d.say(kind, WARNING);
        });
        settle_ticks(&mut rt);
        assert!(within(element(&rt, "toast").rect, stage));
        complete(&rt, "toast-close");
        let words = element(&rt, "toast-words");
        assert!(
            words.rect[3] > 0.0 && within(words.rect, stage),
            "{words:?}"
        );
        rt.update(|_, tx| tx.scroll_to_instant("toast-words", 0.0, 100_000.0));
        settle_ticks(&mut rt);
        let text = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref() == Some(WARNING))
            .unwrap();
        assert!(text.rect[1] + text.rect[3] >= words.rect[1], "{text:?}");
        assert!(text.visible[3] > 0.0, "{text:?}");
        assert!(
            text.rect[1] + text.rect[3] <= words.rect[1] + words.rect[3] + 0.5,
            "the ending is reachable: {text:?} within {words:?}"
        );
        assert_eq!(element(&rt, "phone-stage").rect, stage);
        assert_eq!(element(&rt, "phone-composer").rect, composer);
        assert!(rt.accessibility_json().to_string().contains(WARNING));
    }
    no_terminal_input(&client);
}

#[test]
fn phone_toast_touch_scroll_and_cancellation_preserve_draft_and_pause_the_timer() {
    let (client, mut rt) = arrange((320.0, 340.0), false, true);
    rt.update(|d, _| d.say(NoticeKind::Error, WARNING));
    settle_ticks(&mut rt);
    let mut bridge = Bridge::default();
    let draft = bridge.snapshot(&rt).text;
    let view = rt.state.connection.shown.as_ref().unwrap().view.unwrap();
    let offset = client.acquire_view(view).unwrap().scrollbar.offset;
    let words = element(&rt, "toast-words").rect;
    let (x, top, bottom) = (
        words[0] + words[2] / 2.0,
        words[1] + 8.0,
        words[1] + words[3] - 8.0,
    );
    crate::mobile::touch(&mut rt, 1, TouchPhase::Started, x, bottom, 3.0);
    assert!(rt.state.phone.as_ref().unwrap().touch.is_none());
    crate::mobile::touch(&mut rt, 1, TouchPhase::Moved, x, top, 3.1);
    settle_ticks(&mut rt);
    let text = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some(WARNING))
        .unwrap();
    assert!(text.scrolled[1] > 0.0, "{text:?}");
    assert!(rt.state.toasts().next_due().is_none(), "touch pauses timer");
    tick(&mut rt, 13.0);
    assert!(
        rt.state.toasts().front().is_some(),
        "a held notice cannot expire"
    );
    crate::mobile::touch(&mut rt, 2, TouchPhase::Cancelled, x, top, 3.15);
    assert!(rt.state.toasts().next_due().is_none(), "wrong finger");
    crate::mobile::touch(&mut rt, 1, TouchPhase::Cancelled, x, top, 3.2);
    settle_ticks(&mut rt);
    assert!(
        rt.state.toasts().next_due().is_some(),
        "cancellation resumes the timer"
    );
    assert_eq!(bridge.snapshot(&rt).kind, "field");
    assert_eq!(bridge.snapshot(&rt).text, draft);
    assert_eq!(client.acquire_view(view).unwrap().scrollbar.offset, offset);
    no_terminal_input(&client);
    tick(&mut rt, 26.0);
    assert!(
        rt.state.toasts().is_empty(),
        "resumed notice actually expires"
    );
    let (_client, mut control) = arrange((320.0, 340.0), false, true);
    control.update(|d, _| d.say(NoticeKind::Error, WARNING));
    tick(&mut control, 13.0);
    assert!(
        control.state.toasts().is_empty(),
        "untouched control expires"
    );
}

fn tick(rt: &mut Runtime<Desk>, clock: f64) {
    rt.update(|d, tx| {
        d.clock = clock;
        d.expire_notice(tx);
    });
    settle_ticks(rt);
}

#[test]
fn phone_toast_dismiss_preserves_draft_and_advances_the_existing_queue() {
    let (client, mut rt) = arrange((320.0, 340.0), false, true);
    let mut bridge = Bridge::default();
    let draft = bridge.snapshot(&rt).text;
    let keyboard = rt.state.phone.as_ref().unwrap().keyboard;
    rt.update(|d, _| {
        d.say(NoticeKind::Info, "Earlier notice");
        d.say(NoticeKind::Error, WARNING);
    });
    settle_ticks(&mut rt);
    assert_eq!(bridge.snapshot(&rt).kind, "field", "before dismiss");
    let (x, y) = rt.find("toast-close").unwrap();
    crate::mobile::touch(&mut rt, 1, TouchPhase::Started, x, y, 3.0);
    settle_ticks(&mut rt);
    crate::mobile::touch(&mut rt, 1, TouchPhase::Ended, x, y, 3.05);
    settle_ticks(&mut rt);
    assert_eq!(
        rt.state.toasts().front().unwrap().options.text,
        "Earlier notice"
    );
    let owner = rt.state.composer_owner().unwrap();
    assert_eq!(rt.state.composer_draft(&owner).unwrap().edit.text, draft);
    assert_eq!(rt.state.phone.as_ref().unwrap().keyboard, keyboard);
    complete(&rt, "toast-close");
    no_terminal_input(&client);
}

#[test]
fn phone_toast_offer_and_keyboard_dismiss_are_complete_and_run_their_handlers() {
    let (client, mut rt) = arrange((320.0, 340.0), true, true);
    rt.update(|d, _| {
        d.settings.notifications = true;
        d.offer(WARNING, "Turn off notifications", |d| {
            d.settings.notifications = false;
        });
    });
    settle_ticks(&mut rt);
    rt.update(|_, tx| tx.scroll_to_instant("toast-words", 0.0, 100_000.0));
    settle_ticks(&mut rt);
    complete(&rt, "toast-offer");
    let offer = element(&rt, "toast-offer").rect;
    let label = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("Turn off notifications"))
        .unwrap();
    assert!(within(label.rect, offer), "{label:?}");
    assert!(within(label.rect, label.visible), "{label:?}");
    let mut bridge = Bridge::default();
    let draft = bridge.snapshot(&rt).text;
    rt.update(|_, tx| tx.focus("toast-offer", false));
    rt.key(rune::KeyEvent {
        key: rune::Key::Tab,
        mods: rune::Mods {
            shift: true,
            ..rune::Mods::default()
        },
    });
    rt.key(crate::keys::plain(rune::Key::Tab));
    settle_ticks(&mut rt);
    let focused = element(&rt, "toast-offer");
    assert!(focused.focus_visible);
    let viewport = element(&rt, "toast-words").rect;
    let ring = phux_design::tokens::SPACE.focus_ring;
    let clearance = ring.width + ring.offset;
    assert!(focused.rect[1] - clearance >= viewport[1]);
    assert!(
        focused.rect[1] + focused.rect[3] + clearance <= viewport[1] + viewport[3],
        "complete offer ring: {focused:?} in {viewport:?}"
    );
    tap(&mut rt, "toast-offer", 3.0);
    assert!(!rt.state.settings.notifications);
    let owner = rt.state.composer_owner().unwrap();
    assert_eq!(rt.state.composer_draft(&owner).unwrap().edit.text, draft);
    rt.update(|d, tx| {
        d.say(NoticeKind::Error, WARNING);
        tx.focus("toast-close", false);
    });
    settle_ticks(&mut rt);
    rt.key(rune::KeyEvent {
        key: rune::Key::Tab,
        mods: rune::Mods {
            shift: true,
            ..rune::Mods::default()
        },
    });
    rt.key(crate::keys::plain(rune::Key::Tab));
    settle_ticks(&mut rt);
    assert!(element(&rt, "toast-close").focus_visible);
    complete(&rt, "toast-close");
    rt.key(crate::keys::plain(rune::Key::Text(" ".to_owned())));
    settle_ticks(&mut rt);
    assert!(rt.state.toasts().is_empty());
    no_terminal_input(&client);
}

#[test]
fn phone_toast_empty_region_does_not_capture_the_terminal_below_a_short_notice() {
    let (_client, mut rt) = arrange((393.0, 852.0), false, false);
    rt.update(|d, _| d.say(NoticeKind::Info, "Copied"));
    settle_ticks(&mut rt);
    let card = element(&rt, "toast").rect;
    let stage = element(&rt, "phone-stage").rect;
    let (x, y) = (stage[0] + stage[2] / 2.0, card[1] + card[3] + 30.0);
    assert!(y < stage[1] + stage[3]);
    crate::mobile::touch(&mut rt, 1, TouchPhase::Started, x, y, 3.0);
    settle_ticks(&mut rt);
    assert!(rt.state.phone.as_ref().unwrap().touch.is_some());
    crate::mobile::touch(&mut rt, 1, TouchPhase::Cancelled, x, y, 3.1);
}

#[test]
fn phone_toast_reading_position_belongs_to_one_notice_not_the_shared_slot() {
    let (_client, mut rt) = arrange((320.0, 340.0), false, true);
    let first = format!("{}: {WARNING}", crate::machines::LOCAL);
    rt.update(|d, _| d.say(NoticeKind::Error, &first));
    settle_ticks(&mut rt);
    assert!(within(
        element(&rt, "toast-error").rect,
        element(&rt, "toast").rect
    ));
    assert!(within(
        element(&rt, "toast-machine").rect,
        element(&rt, "toast").rect
    ));
    let id = rt.state.toasts().front().unwrap().id;
    rt.update(|_, tx| tx.scroll_to_instant("toast-words", 0.0, 100_000.0));
    settle_ticks(&mut rt);
    assert!(message_offset(&rt, &first) > 0.0);
    let first_offset = message_offset(&rt, &first);
    rt.update(|d, _| d.say(NoticeKind::Error, &first));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.toasts().front().unwrap().id, id);
    assert!(
        message_offset(&rt, &first) > 0.0,
        "a repeat preserves reading"
    );
    let next = format!("A different warning. {WARNING}");
    rt.update(|d, _| d.say(NoticeKind::Error, &next));
    settle_ticks(&mut rt);
    assert_eq!(
        message_offset(&rt, &next),
        0.0,
        "a new notice opens at its start"
    );
    rt.update(|_, tx| tx.scroll_to_instant("toast-words", 0.0, 100_000.0));
    settle_ticks(&mut rt);
    rt.update(|d, _| d.dismiss_notice());
    settle_ticks(&mut rt);
    assert_eq!(rt.state.toasts().front().unwrap().id, id);
    assert_eq!(
        message_offset(&rt, &first),
        first_offset,
        "an older notice retains only its own reading position"
    );
}

fn message_offset(rt: &Runtime<Desk>, words: &str) -> f32 {
    rt.elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some(words))
        .unwrap()
        .scrolled[1]
}
