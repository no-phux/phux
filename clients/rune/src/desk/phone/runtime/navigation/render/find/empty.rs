//! Empty Find has no navigation yet, but keeps its complete controls in place.
use super::*;
use crate::ui::element;

fn disabled(rt: &Runtime<Desk>, key: &str) -> bool {
    fn node<'a>(value: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        if value["key"] == key {
            return Some(value);
        }
        value["children"]
            .as_array()?
            .iter()
            .find_map(|c| node(c, key))
    }
    let tree = rt.accessibility_json();
    node(&tree, key).unwrap()["states"]
        .as_array()
        .is_some_and(|states| states.iter().any(|s| s == "disabled"))
}

fn controls(phone: bool) -> [&'static str; 2] {
    if phone {
        ["phone-find-older", "phone-find-newer"]
    } else {
        ["find-older", "find-newer"]
    }
}

#[test]
fn empty_find_navigation_is_disabled_without_resizing_its_controls() {
    for (size, phone, native) in SIZES {
        for large in [false, true] {
            for light in [false, true] {
                let (client, mut rt) = scene(size, phone, native, large, light);
                // Match the exporter: commit the final viewport's empty query
                // before measuring the pane-relative desktop toolbar.
                query(&mut rt, "");
                let keys = controls(phone);
                let rects = keys.map(|key| element(&rt, key).rect);
                let field = element(&rt, "find-query").rect;
                for key in keys {
                    assert!(disabled(&rt, key), "{size:?} {key}");
                    assert!(!element(&rt, key).focusable);
                    assert!(!rt.accessibility_action(key, rune::accesskit::Action::Click, None));
                    tap(&mut rt, key, 0.1);
                }
                assert!(rt.state.connection.find_query.text.is_empty());
                assert!(
                    element(&rt, "find-query").focused,
                    "{size:?} phone={phone} native={native} large={large} light={light}"
                );
                for (key, rect) in keys.into_iter().zip(rects) {
                    assert_eq!(element(&rt, key).rect, rect);
                }
                assert_eq!(element(&rt, "find-query").rect, field);
                query(&mut rt, "permission denied");
                for (key, rect) in keys.into_iter().zip(rects) {
                    assert!(!disabled(&rt, key), "{size:?} {key}");
                    assert!(element(&rt, key).focusable);
                    assert_eq!(element(&rt, key).rect[2..], rect[2..]);
                    if phone {
                        assert_eq!(element(&rt, key).rect, rect);
                    }
                }
                // Desktop status text already reflows the inline toolbar.
                // Clearing must restore the unavailable state too.
                query(&mut rt, "");
                for key in keys {
                    assert!(disabled(&rt, key));
                    assert!(!element(&rt, key).focusable);
                }
                no_terminal_input(&client);
            }
        }
    }
}

#[test]
fn empty_phone_find_tabs_directly_to_done_then_typing_restores_navigation() {
    for native in [false, true] {
        let (client, mut rt) = scene((320, 340), true, native, true, false);
        rt.key(crate::keys::plain(Key::Tab));
        settle_for_snapshot(&mut rt);
        assert!(element(&rt, "phone-find-done").focus_visible);
        rt.key(rune::KeyEvent {
            key: Key::Tab,
            mods: rune::Mods {
                shift: true,
                ..rune::Mods::default()
            },
        });
        settle_for_snapshot(&mut rt);
        assert!(element(&rt, "find-query").focused);
        rt.key(crate::keys::plain(Key::Text("permission denied".into())));
        settle_for_snapshot(&mut rt);
        rt.key(crate::keys::plain(Key::Tab));
        settle_for_snapshot(&mut rt);
        assert!(element(&rt, "phone-find-older").focus_visible);
        rt.key(crate::keys::plain(Key::Text(" ".into())));
        settle_for_snapshot(&mut rt);
        assert_eq!(rt.state.connection.find.as_ref().unwrap().index, Some(0));
        no_terminal_input(&client);
    }
}

#[test]
fn desktop_find_with_no_matches_can_still_refresh_new_output() {
    let (client, mut rt) = scene((1100, 720), false, false, false, false);
    query(&mut rt, "later output");
    assert!(!disabled(&rt, "find-older"));
    client
        .feed(phux_wire_fixtures::output(
            &ResourceId::local(1),
            2,
            b"\r\nlater output",
        ))
        .unwrap();
    settle_for_snapshot(&mut rt);
    assert!(rt.accessibility_action("find-older", rune::accesskit::Action::Click, None));
    settle_for_snapshot(&mut rt);
    assert_eq!(rt.state.connection.find.as_ref().unwrap().index, Some(0));
    no_terminal_input(&client);
}

#[test]
fn empty_desktop_find_mouse_keeps_editing_and_tab_skips_navigation() {
    let (client, mut rt) = scene((1100, 720), false, false, false, false);
    query(&mut rt, "");
    for key in controls(false) {
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle_for_snapshot(&mut rt);
        assert!(element(&rt, "find-query").focused);
        assert!(rt.state.connection.find_query.focused);
    }
    let mut reached_close = false;
    for _ in 0..8 {
        rt.key(crate::keys::plain(Key::Tab));
        settle_for_snapshot(&mut rt);
        for key in controls(false) {
            assert!(!element(&rt, key).focused);
        }
        if element(&rt, "find-close").focused {
            reached_close = true;
            break;
        }
    }
    assert!(
        reached_close,
        "the available Close remains keyboard reachable"
    );
    no_terminal_input(&client);
}

#[test]
fn disabled_phone_find_taps_keep_drawn_and_native_replacement_typing_in_the_field() {
    use crate::desk::native_input::{Action, Bridge, Operation};
    for native in [false, true] {
        let size = if native { (320, 340) } else { (320, 568) };
        let (client, mut rt) = scene(size, true, native, true, false);
        query(&mut rt, "");
        let keyboard = rt.state.phone.as_ref().unwrap().keyboard;
        let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
        let layout = format!("{:?}", rt.state.connection.layout);
        super::behavior::whole(&rt, "phone-find-older");
        tap(&mut rt, "phone-find-older", 0.1);
        rt.update(|d, tx| d.soft(&Soft::Char('z'), tx));
        settle_for_snapshot(&mut rt);
        assert_eq!(rt.state.connection.find_query.text, "z");
        tap(&mut rt, "phone-find-clear", 0.3);
        super::behavior::whole(&rt, "phone-find-newer");
        tap(&mut rt, "phone-find-newer", 0.5);
        let mut bridge = Bridge::default();
        let field = bridge.snapshot(&rt);
        assert!(field.wanted && field.kind == "field" && field.text.is_empty());
        assert!(
            bridge
                .apply(
                    &mut rt,
                    Operation {
                        token: field.token,
                        revision: field.revision,
                        action: Action::Replace {
                            expected: field.text,
                            text: "permission denied".into(),
                            anchor: 17,
                            focus: 17,
                        },
                    }
                )
                .unwrap()
        );
        settle_for_snapshot(&mut rt);
        assert_eq!(rt.state.connection.find.as_ref().unwrap().index, Some(1));
        assert_eq!(rt.state.phone.as_ref().unwrap().keyboard, keyboard);
        assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
        assert_eq!(format!("{:?}", rt.state.connection.layout), layout);
        no_terminal_input(&client);
    }
}
