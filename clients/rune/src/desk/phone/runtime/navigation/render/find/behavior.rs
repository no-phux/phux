//! Whole controls, useful typing width and unchanged search/input semantics.
use super::*;
use crate::ui::element;

fn inside(inner: [f32; 4], outer: [f32; 4]) {
    for axis in [0, 1] {
        assert!(inner[axis] >= outer[axis] - 0.5, "{inner:?} vs {outer:?}");
        assert!(
            inner[axis] + inner[axis + 2] <= outer[axis] + outer[axis + 2] + 0.5,
            "{inner:?} vs {outer:?}"
        );
    }
}

pub(super) fn whole(rt: &Runtime<Desk>, key: &str) {
    let control = element(rt, key);
    assert!(!control.inert && !control.exiting, "{control:?}");
    assert!(
        control.rect[2] >= 44.0 && control.rect[3] >= 44.0,
        "{control:?}"
    );
    inside(control.rect, control.visible);
    inside(control.rect, [0.0, 0.0, rt.viewport.0, rt.viewport.1]);
    for child in rt.elements().into_iter().filter(|e| {
        e.path.starts_with(&format!("{}/", control.path)) && e.text.is_some() && !e.exiting
    }) {
        inside(child.rect, control.rect);
        inside(child.rect, child.visible);
    }
}

#[test]
fn phone_find_keeps_query_and_complete_controls_above_the_keyboard() {
    for (size, phone, native) in SIZES {
        if !phone {
            continue;
        }
        for large in [false, true] {
            for light in [false, true] {
                let (_, mut rt) = scene(size, phone, native, large, light);
                let pane = element(&rt, "phone-spatial-stage").rect;
                for value in ["", "permission denied", "permission denied on staging"] {
                    query(&mut rt, value);
                    let field = element(&rt, "find-query");
                    assert!(field.rect[2] >= size.0 as f32 * 0.65, "{field:?}");
                    inside(field.rect, field.visible);
                    let navigation = if value == "permission denied on staging" {
                        vec!["phone-find-clear"]
                    } else {
                        vec!["phone-find-older", "phone-find-newer"]
                    };
                    for key in navigation.into_iter().chain(["phone-find-done"]) {
                        whole(&rt, key);
                    }
                    let dock = element(&rt, "phone-find").rect;
                    let accessory = element(&rt, "phone-accessory").rect;
                    assert!(dock[1] + dock[3] <= accessory[1] + 0.5);
                    assert!(pane[3] >= 44.0, "{size:?}: {pane:?}");
                    assert_eq!(element(&rt, "phone-spatial-stage").rect, pane);
                }
            }
        }
    }
}

#[test]
fn phone_find_steps_preserve_editing_and_cancelled_done_preserves_the_search() {
    let (client, mut rt) = scene((320, 340), true, true, true, false);
    query(&mut rt, "permission denied");
    let layout = format!("{:?}", rt.state.connection.layout);
    let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    let keyboard = rt.state.phone.as_ref().unwrap().keyboard;
    assert_eq!(rt.state.connection.find.as_ref().unwrap().index, Some(1));
    tap(&mut rt, "phone-find-older", 0.1);
    assert_eq!(rt.state.connection.find.as_ref().unwrap().index, Some(0));
    tap(&mut rt, "phone-find-newer", 0.3);
    assert_eq!(rt.state.connection.find.as_ref().unwrap().index, Some(1));
    assert!(rt.state.connection.find_query.focused);
    assert_eq!(rt.state.connection.find_query.text, "permission denied");
    let (x, y) = rt.find("phone-find-done").unwrap();
    rt.touch(19, TouchPhase::Started, x, y, 0.5);
    settle_ticks(&mut rt);
    rt.touch(19, TouchPhase::Cancelled, x, y, 0.55);
    settle_ticks(&mut rt);
    assert!(rt.state.connection.find.is_some());
    assert!(rt.state.connection.find_query.focused);
    assert!(element(&rt, "find-query").focused);
    rt.key(crate::keys::plain(Key::Text("x".into())));
    settle_ticks(&mut rt);
    assert_eq!(rt.state.connection.find_query.text, "permission deniedx");
    assert_eq!(rt.state.phone.as_ref().unwrap().keyboard, keyboard);
    assert_eq!(format!("{:?}", rt.state.connection.layout), layout);
    assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
    no_terminal_input(&client);
}

#[test]
fn phone_find_keyboard_reaches_each_control_and_done_or_escape_closes_it() {
    for key in [Key::Text(" ".into()), Key::Escape] {
        let (client, mut rt) = scene((320, 340), true, true, true, false);
        query(&mut rt, "permission denied");
        for target in ["phone-find-older", "phone-find-newer", "phone-find-done"] {
            rt.key(crate::keys::plain(Key::Tab));
            settle_for_snapshot(&mut rt);
            let control = element(&rt, target);
            assert!(control.focused && control.focus_visible, "{control:?}");
            whole(&rt, target);
        }
        // Rune's native button convention is Space, not Return. Return
        // on a focused button must not type behind the still-open search.
        rt.key(crate::keys::plain(Key::Enter));
        settle_for_snapshot(&mut rt);
        assert!(rt.state.connection.find.is_some());
        no_terminal_input(&client);
        rt.key(crate::keys::plain(key.clone()));
        settle_for_snapshot(&mut rt);
        assert!(rt.state.connection.find.is_none(), "{key:?}");
        assert!(!rt.state.connection.find_query.focused);
        no_terminal_input(&client);
    }
}

#[test]
fn phone_find_touch_and_accessibility_done_close_without_typing() {
    for native in [false, true] {
        let (client, mut rt) = scene((393, 852), true, native, false, false);
        query(&mut rt, "permission denied");
        tap(&mut rt, "phone-find-done", 0.1);
        assert!(rt.state.connection.find.is_none());
        rt.update(|d, _| d.open_find());
        settle_for_snapshot(&mut rt);
        assert!(rt.accessibility_action("phone-find-done", rune::accesskit::Action::Click, None));
        settle_for_snapshot(&mut rt);
        assert!(rt.state.connection.find.is_none());
        no_terminal_input(&client);
    }
}

#[test]
fn phone_find_focused_controls_keep_soft_keys_and_native_text_out_of_the_terminal() {
    use crate::desk::native_input::{Action, Bridge, Operation};

    for native in [false, true] {
        let (client, mut rt) = scene((320, 340), true, native, true, false);
        query(&mut rt, "permission denied");
        let mut bridge = Bridge::default();
        let field = bridge.snapshot(&rt);
        assert_eq!(field.kind, "field");
        for target in ["phone-find-older", "phone-find-newer", "phone-find-done"] {
            rt.key(crate::keys::plain(Key::Tab));
            settle_for_snapshot(&mut rt);
            assert!(element(&rt, target).focused);
            rt.key(crate::keys::plain(Key::Text("must not type".into())));
            rt.paste("must not paste");
            rt.update(|d, tx| {
                let phone = d.phone.as_mut().unwrap();
                phone.ctrl = true;
                phone.alt = true;
                phone.shift = true;
                phone.capital = true;
                d.soft(&Soft::Char('x'), tx);
            });
            settle_for_snapshot(&mut rt);
            let phone = rt.state.phone.as_ref().unwrap();
            assert!(!phone.ctrl && !phone.alt && !phone.shift && !phone.capital);
            let snapshot = bridge.snapshot(&rt);
            assert_eq!(snapshot.kind, "none", "a toolbar button is not an editor");
            assert!(!snapshot.wanted);
            assert!(
                !bridge
                    .apply(
                        &mut rt,
                        Operation {
                            token: field.token,
                            revision: field.revision,
                            action: Action::Text {
                                text: "stale field text".into(),
                            },
                        },
                    )
                    .unwrap()
            );
            assert!(
                !bridge
                    .apply(
                        &mut rt,
                        Operation {
                            token: snapshot.token,
                            revision: snapshot.revision,
                            action: Action::Text {
                                text: "must not type".into(),
                            },
                        },
                    )
                    .unwrap()
            );
            no_terminal_input(&client);
            assert_eq!(rt.state.connection.find_query.text, "permission denied");
            assert!(rt.state.connection.find.is_some());
        }
    }
}
