//! Case matching is an independent, visibly checked choice, not a radio group.
use super::*;
use crate::ui::element;
use rune::a11y::Action;

const QUERY: &str = "CaseSensitive";

fn mixed(size: (u32, u32), light: bool) -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = scene(size, false, false, false, light);
    client
        .feed(phux_wire_fixtures::output(
            &ResourceId::local(1),
            2,
            b"\x1b[2J\x1b[HCaseSensitive\r\ncasesensitive\r\nCASESENSITIVE\r\nready",
        ))
        .unwrap();
    query(&mut rt, QUERY);
    assert_eq!(status(&rt), "1 of 3");
    (client, rt)
}

fn status(rt: &Runtime<Desk>) -> String {
    rt.state
        .connection
        .find
        .as_ref()
        .unwrap()
        .status(&rt.state.connection.find_query.text)
}

fn checked(rt: &Runtime<Desk>) -> bool {
    fn find(node: &rune::rune_json::Value) -> Option<&rune::rune_json::Value> {
        if node["key"] == "find-case" {
            return Some(node);
        }
        node["children"].as_array()?.iter().find_map(find)
    }
    let tree = rt.accessibility_json();
    let control = find(&tree).expect("the case checkbox");
    assert_eq!(control["role"], "check-box");
    assert_eq!(control["name"], "Match case");
    control["states"]
        .as_array()
        .unwrap()
        .iter()
        .any(|state| state == "checked")
}

#[test]
fn find_case_checkbox_announces_and_reverses_the_real_search() {
    let (client, mut rt) = mixed((1100, 720), false);
    assert!(!checked(&rt));
    for expected in [true, false] {
        assert!(rt.accessibility_action("find-case", Action::Click, None));
        settle_for_snapshot(&mut rt);
        assert_eq!(checked(&rt), expected);
        assert_eq!(status(&rt), if expected { "1 of 1" } else { "1 of 3" });
        assert_eq!(rt.state.connection.find_query.text, QUERY);
    }
    no_terminal_input(&client);
}

#[test]
fn find_case_pointer_toggle_keeps_replacement_typing_in_the_query() {
    let (client, mut rt) = mixed((640, 360), true);
    rt.update(|d, _| d.connection.find_query.set_selection(0, QUERY.len()));
    settle_for_snapshot(&mut rt);
    for expected in [true, false] {
        let (x, y) = rt.find("find-case").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle_for_snapshot(&mut rt);
        assert_eq!(checked(&rt), expected);
        assert!(element(&rt, "find-query").focused);
        assert!(rt.state.connection.find_query.focused);
    }
    rt.key(crate::keys::plain(Key::Text("x".into())));
    settle_for_snapshot(&mut rt);
    assert_eq!(rt.state.connection.find_query.text, "x");
    no_terminal_input(&client);
}

#[test]
fn find_case_keyboard_toggle_owns_typing_paste_and_escape() {
    let (client, mut rt) = mixed((640, 360), false);
    rt.key(crate::keys::plain(Key::Tab));
    settle_for_snapshot(&mut rt);
    assert!(element(&rt, "find-case").focus_visible);
    for expected in [true, false] {
        rt.key(crate::keys::plain(Key::Text(" ".into())));
        settle_for_snapshot(&mut rt);
        assert_eq!(checked(&rt), expected);
        assert_eq!(status(&rt), if expected { "1 of 1" } else { "1 of 3" });
    }
    rt.key(crate::keys::plain(Key::Enter));
    rt.key(crate::keys::plain(Key::Text("must not type".into())));
    rt.paste("must not paste");
    settle_for_snapshot(&mut rt);
    assert!(!checked(&rt), "Return is not native checkbox activation");
    assert_eq!(rt.state.connection.find_query.text, QUERY);
    no_terminal_input(&client);
    rt.key(crate::keys::plain(Key::Escape));
    settle_for_snapshot(&mut rt);
    assert!(rt.state.connection.find.is_none());
    no_terminal_input(&client);
}

#[test]
fn find_case_covering_confirmation_does_not_change_search() {
    for held in [false, true] {
        let (client, mut rt) = mixed((640, 360), false);
        let (x, y) = rt.find("find-case").unwrap();
        if held {
            rt.pointer_down(x, y);
        }
        rt.update(|d, _| d.pending = Some(crate::desk::Pending::Close(ResourceId::local(1))));
        settle_for_snapshot(&mut rt);
        if held {
            rt.pointer_up(x, y);
        } else {
            rt.accessibility_action("find-case", Action::Click, None);
        }
        settle_for_snapshot(&mut rt);
        assert!(!rt.state.connection.find.as_ref().unwrap().case_sensitive);
        assert_eq!(status(&rt), "1 of 3");
        assert!(rt.state.pending.is_some());
        no_terminal_input(&client);
    }
}

#[test]
fn find_case_cancelled_touch_and_covering_sheet_leave_the_search_unchanged() {
    let (client, mut rt) = mixed((640, 360), true);
    let (x, y) = rt.find("find-case").unwrap();
    rt.touch(19, TouchPhase::Started, x, y, 0.1);
    settle_for_snapshot(&mut rt);
    rt.touch(19, TouchPhase::Cancelled, x, y, 0.2);
    settle_for_snapshot(&mut rt);
    assert!(!checked(&rt));
    rt.update(|d, _| d.inbox.open = true);
    settle_for_snapshot(&mut rt);
    assert!(!rt.accessibility_action("find-case", Action::Click, None));
    assert!(!rt.state.connection.find.as_ref().unwrap().case_sensitive);
    assert_eq!(status(&rt), "1 of 3");
    no_terminal_input(&client);
}

/// The same case data is painted on the unchanged application baseline too.
#[test]
fn terminal_case_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for size in [(1100, 720), (640, 360)] {
        for (theme, light) in [("dark", false), ("light", true)] {
            for mode in ["normal", "more", "forced"] {
                let (client, mut rt) = mixed(size, light);
                rt.set_system_increased_contrast(mode == "more");
                if mode == "forced" {
                    rt.set_system_contrast(Some(crate::test_support::visual::forced_colors(
                        !light,
                    )));
                }
                let mut renderer = app_renderer(gpu);
                for state in ["off", "on", "hover", "focused"] {
                    if state == "on" {
                        rt.update(|d, _| d.toggle_find_case());
                    }
                    if state == "hover" {
                        let bounds = element(&rt, "find-case").rect;
                        rt.pointer_move(bounds[0] + 8.0, bounds[1] + bounds[3] / 2.0);
                    }
                    if state == "focused" {
                        rt.pointer_move(0.0, 0.0);
                        rt.key(crate::keys::plain(Key::Tab));
                    }
                    settle_for_snapshot(&mut rt);
                    renderer.paint(
                        &mut rt,
                        (size.0 * 2, size.1 * 2),
                        &format!(
                            "terminal-case-{state}-{theme}-{mode}-{}x{}-2x",
                            size.0, size.1
                        ),
                    );
                }
                no_terminal_input(&client);
            }
        }
    }
}
