//! No matches offers a field edit, without changing terminal or keyboard ownership.
use super::behavior::whole;
use super::*;
use crate::ui::element;

#[test]
fn phone_find_recovery_reuses_the_navigation_slot_without_shrinking_the_query() {
    for (size, phone, native) in SIZES {
        if !phone {
            continue;
        }
        for large in [false, true] {
            for light in [false, true] {
                let (client, mut rt) = scene(size, phone, native, large, light);
                query(&mut rt, "permission denied");
                let field = element(&rt, "find-query").rect;
                let pane = element(&rt, "phone-spatial-stage").rect;
                let older = element(&rt, "phone-find-older").rect;
                let newer = element(&rt, "phone-find-newer").rect;
                let slot = [older[0], older[1], newer[0] + newer[2] - older[0], older[3]];
                query(&mut rt, "permission denied on staging");
                whole(&rt, "phone-find-clear");
                assert_eq!(element(&rt, "phone-find-clear").rect, slot);
                assert_eq!(
                    element(&rt, "phone-find-clear").label.as_deref(),
                    Some("Clear search")
                );
                assert!(rt.find("phone-find-older").is_none());
                assert!(rt.find("phone-find-newer").is_none());
                assert_eq!(element(&rt, "find-query").rect, field);
                tap(&mut rt, "phone-find-clear", 0.1);
                assert!(rt.state.connection.find_query.text.is_empty());
                assert!(element(&rt, "find-query").focused);
                assert!(rt.find("phone-find-clear").is_none());
                assert!(rt.find("phone-find-older").is_some());
                assert_eq!(element(&rt, "find-query").rect, field);
                assert_eq!(element(&rt, "phone-spatial-stage").rect, pane);
                no_terminal_input(&client);
            }
        }
    }
}

#[test]
fn phone_find_recovery_keyboard_and_accessibility_return_to_replacement_typing() {
    for keyboard in [false, true] {
        let (client, mut rt) = scene((320, 340), true, true, true, false);
        query(&mut rt, "permission denied on staging");
        let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
        let layout = format!("{:?}", rt.state.connection.layout);
        let preference = rt.state.phone.as_ref().unwrap().keyboard;
        if keyboard {
            rt.key(crate::keys::plain(Key::Tab));
            settle_for_snapshot(&mut rt);
            assert!(element(&rt, "phone-find-clear").focus_visible);
            rt.key(crate::keys::plain(Key::Text(" ".into())));
        } else {
            assert!(rt.accessibility_action(
                "phone-find-clear",
                rune::accesskit::Action::Click,
                None
            ));
        }
        settle_for_snapshot(&mut rt);
        assert!(element(&rt, "find-query").focused);
        rt.key(crate::keys::plain(Key::Text("permission denied".into())));
        settle_for_snapshot(&mut rt);
        assert_eq!(rt.state.connection.find.as_ref().unwrap().index, Some(1));
        assert_eq!(rt.state.phone.as_ref().unwrap().keyboard, preference);
        assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
        assert_eq!(format!("{:?}", rt.state.connection.layout), layout);
        no_terminal_input(&client);
    }
}

#[test]
fn phone_find_recovery_cancellation_and_covering_modal_leave_the_query() {
    let (client, mut rt) = scene((393, 480), true, true, false, false);
    let value = "permission denied on staging";
    query(&mut rt, value);
    let (x, y) = rt.find("phone-find-clear").unwrap();
    rt.touch(19, TouchPhase::Started, x, y, 0.1);
    settle_ticks(&mut rt);
    rt.touch(19, TouchPhase::Cancelled, x, y, 0.2);
    settle_ticks(&mut rt);
    assert!(element(&rt, "find-query").focused);
    assert_eq!(rt.state.connection.find_query.text, value);
    rt.update(|d, _| d.inbox.open = true);
    settle_for_snapshot(&mut rt);
    assert!(!rt.accessibility_action("phone-find-clear", rune::accesskit::Action::Click, None));
    assert_eq!(rt.state.connection.find_query.text, value);
    no_terminal_input(&client);
}

#[test]
fn phone_find_recovery_cancels_composition_and_rejects_a_stale_native_edit() {
    use crate::desk::native_input::{Action, Bridge, Operation};
    let (client, mut rt) = scene((320, 340), true, true, true, false);
    query(&mut rt, "permission denied on staging");
    let mut bridge = Bridge::default();
    let before = bridge.snapshot(&rt);
    assert!(
        bridge
            .apply(
                &mut rt,
                Operation {
                    token: before.token,
                    revision: before.revision,
                    action: Action::Preedit {
                        text: "é".into(),
                        anchor: 1,
                        focus: 1
                    },
                }
            )
            .unwrap()
    );
    let stale = bridge.snapshot(&rt);
    assert!(rt.state.connection.find_query.is_composing());
    tap(&mut rt, "phone-find-clear", 0.3);
    assert!(!rt.state.connection.find_query.is_composing());
    assert!(
        !bridge
            .apply(
                &mut rt,
                Operation {
                    token: stale.token,
                    revision: stale.revision,
                    action: Action::Replace {
                        expected: stale.text,
                        text: "stale".into(),
                        anchor: 5,
                        focus: 5
                    },
                }
            )
            .unwrap()
    );
    let cleared = bridge.snapshot(&rt);
    assert!(cleared.wanted && cleared.text.is_empty());
    assert!(
        bridge
            .apply(
                &mut rt,
                Operation {
                    token: cleared.token,
                    revision: cleared.revision,
                    action: Action::Replace {
                        expected: cleared.text,
                        text: "permission denied".into(),
                        anchor: 17,
                        focus: 17,
                    },
                }
            )
            .unwrap()
    );
    assert_eq!(rt.state.connection.find_query.text, "permission denied");
    assert_eq!(rt.state.connection.find.as_ref().unwrap().index, Some(1));
    no_terminal_input(&client);
}

#[test]
fn phone_find_no_matches_can_still_refresh_new_output_with_return() {
    for key in [Key::Enter, Key::Up, Key::Down] {
        let (client, mut rt) = scene((393, 480), true, true, false, false);
        query(&mut rt, "later output");
        client
            .feed(phux_wire_fixtures::output(
                &ResourceId::local(1),
                2,
                b"\r\nlater output",
            ))
            .unwrap();
        settle_for_snapshot(&mut rt);
        rt.key(crate::keys::plain(key));
        settle_for_snapshot(&mut rt);
        assert_eq!(rt.state.connection.find.as_ref().unwrap().index, Some(0));
        assert!(rt.find("phone-find-clear").is_none());
        assert!(rt.find("phone-find-older").is_some());
        no_terminal_input(&client);
    }
}

#[test]
fn phone_find_recovery_cannot_edit_while_a_confirmation_owns_input() {
    for held in [false, true] {
        let (client, mut rt) = scene((393, 480), true, true, false, false);
        let value = "permission denied on staging";
        query(&mut rt, value);
        let (x, y) = rt.find("phone-find-clear").unwrap();
        if held {
            rt.touch(19, TouchPhase::Started, x, y, 0.1);
            settle_ticks(&mut rt);
        }
        rt.update(|d, _| d.pending = Some(crate::desk::Pending::Close(ResourceId::local(1))));
        settle_for_snapshot(&mut rt);
        if held {
            rt.touch(19, TouchPhase::Ended, x, y, 0.2);
        } else {
            rt.accessibility_action("phone-find-clear", rune::accesskit::Action::Click, None);
        }
        settle_for_snapshot(&mut rt);
        assert_eq!(rt.state.connection.find_query.text, value);
        assert!(rt.state.pending.is_some());
        no_terminal_input(&client);
    }
}

#[test]
fn phone_find_recovery_focused_control_traps_input_and_can_reopen_a_blurred_query() {
    use crate::desk::native_input::Bridge;
    let (client, mut rt) = scene((320, 340), true, true, true, false);
    let value = "permission denied on staging";
    query(&mut rt, value);
    rt.key(crate::keys::plain(Key::Tab));
    settle_for_snapshot(&mut rt);
    assert!(element(&rt, "phone-find-clear").focused);
    assert_eq!(Bridge::default().snapshot(&rt).kind, "none");
    rt.key(crate::keys::plain(Key::Text("must not type".into())));
    rt.paste("must not paste");
    rt.update(|d, tx| d.soft(&Soft::Char('x'), tx));
    settle_for_snapshot(&mut rt);
    assert_eq!(rt.state.connection.find_query.text, value);
    no_terminal_input(&client);
    rt.update(|d, tx| {
        d.connection.find_query.focused = false;
        tx.blur();
    });
    settle_for_snapshot(&mut rt);
    tap(&mut rt, "phone-find-clear", 0.3);
    assert!(element(&rt, "find-query").focused);
    assert!(rt.state.connection.find_query.text.is_empty());
    no_terminal_input(&client);
}
