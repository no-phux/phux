//! A whole readable row, its actual hit path and unchanged action ownership.
use super::*;
use crate::test_support::drive::inside;
use crate::ui::element;

const ACTIONS: [&str; 14] = [
    "phone-action-NewTerminal",
    "phone-action-NewSession",
    "phone-action-Find",
    "phone-action-SplitRight",
    "phone-action-SplitDown",
    "phone-action-RenameTab",
    "phone-action-RenameSession",
    "phone-action-Inbox",
    "phone-action-Machines",
    "phone-action-Settings",
    "phone-action-news",
    "phone-action-CloseTerminal",
    "phone-action-CloseTab",
    "phone-action-CloseSession",
];

fn readable(rt: &Runtime<Desk>, key: &str) {
    let control = element(rt, key);
    assert!(
        control.rect[2] >= 44.0 && control.rect[3] >= 44.0,
        "{control:?}"
    );
    assert!(!control.inert && !control.exiting, "{control:?}");
    inside(control.rect, control.visible);
    inside(control.rect, [0.0, 0.0, rt.viewport().0, rt.viewport().1]);
    for child in rt.elements().into_iter().filter(|e| {
        !e.exiting && e.path.starts_with(&format!("{}/", control.path)) && e.text.is_some()
    }) {
        inside(child.rect, control.rect);
        inside(child.rect, child.visible);
    }
}

fn whole(rt: &Runtime<Desk>, key: &str) {
    readable(rt, key);
    let control = element(rt, key);
    let [x, y, w, h] = control.rect;
    for (dx, dy) in [
        (2.0, 2.0),
        (w - 2.0, 2.0),
        (2.0, h - 2.0),
        (w - 2.0, h - 2.0),
    ] {
        let hit = rt.element_at(x + dx, y + dy).expect("a real target");
        assert!(
            hit.path() == control.path || hit.path().starts_with(&format!("{}/", control.path)),
            "{key}: {hit:?}"
        );
    }
}

#[expect(
    clippy::print_stdout,
    reason = "the printed geometry is this acceptance test's evidence"
)]
fn focus(rt: &mut Runtime<Desk>, key: &str) {
    super::super::super::canvas::focus_by_tab(rt, key);
    settle_for_snapshot(rt);
    let control = element(rt, key);
    println!("{:?} {key}: {:?}", rt.viewport(), control.rect);
    assert!(control.focused && control.focus_visible, "{control:?}");
    whole(rt, key);
    let ring = phux_design::tokens::SPACE.focus_ring;
    let pad = ring.width + ring.offset;
    let [x, y, w, h] = control.rect;
    let list = element(rt, "phone-actions-list");
    let clip = if control.path.starts_with(&format!("{}/", list.path)) {
        list.rect
    } else {
        [0.0, 0.0, rt.viewport().0, rt.viewport().1]
    };
    inside([x - pad, y - pad, w + 2.0 * pad, h + 2.0 * pad], clip);
}

fn no_input(client: &Client) {
    for bytes in client.take_outbound() {
        assert!(
            !matches!(
                FrameKind::decode(&bytes).unwrap().0,
                FrameKind::InputKey { .. }
                    | FrameKind::InputPaste { .. }
                    | FrameKind::InputMouse { .. }
            ),
            "Actions sent input into the terminal"
        );
    }
}

#[test]
fn phone_actions_reveal_whole_rows_and_rings_at_requested_text_sizes() {
    for (size, native) in SIZES {
        for (_, category) in TEXT {
            for light in [false, true] {
                let (client, mut rt) = scene(size, native, category, light);
                let layout = format!("{:?}", rt.state.connection.layout);
                let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
                for key in ACTIONS {
                    focus(&mut rt, key);
                    readable(&rt, "phone-navigation-close");
                }
                assert!(rt.find("phone-navigation-dock-close").is_none());
                assert_eq!(format!("{:?}", rt.state.connection.layout), layout);
                assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
                assert_eq!(rt.state.phone_page(), Some(Page::Actions));
                no_input(&client);
                // Round header controls do not have square hit corners.
                // Exercise their real centre instead of treating element_at's
                // decorative grabber pick as interactive hit dispatch.
                tap(&mut rt, "phone-navigation-close", 4.0);
                settle_for_snapshot(&mut rt);
                assert!(rt.state.phone_page().is_none());
                no_input(&client);
            }
        }
    }
}

#[test]
fn phone_actions_long_names_wrap_at_the_full_requested_font_size() {
    let (_, mut rt) = scene((320, 340), true, TEXT[1].1, false);
    focus(&mut rt, "phone-action-Find");
    let line = crate::ui::tokens::phone::ty(rt.state.content_size().factor())
        .label
        .line_px();
    let label = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some("Find in terminal"))
        .expect("the visible complete name");
    assert!(
        label.rect[3] >= 2.0 * line - 0.5,
        "{label:?}, requested line {line}"
    );
}

#[test]
fn phone_actions_wrapped_settings_keeps_touch_keyboard_and_accessibility_semantics() {
    for activation in ["touch", "enter", "space", "accessibility"] {
        let (client, mut rt) = scene((320, 340), true, TEXT[1].1, false);
        focus(&mut rt, "phone-action-Settings");
        let keyboard = rt.state.phone.as_ref().unwrap().keyboard;
        match activation {
            "touch" => tap(&mut rt, "phone-action-Settings", 1.0),
            "enter" => {
                rt.key(crate::keys::plain(Key::Enter));
            }
            "space" => {
                rt.key(crate::keys::plain(Key::Text(" ".into())));
            }
            _ => assert!(rt.accessibility_action(
                "phone-action-Settings",
                rune::a11y::Action::Click,
                None
            )),
        }
        settle_for_snapshot(&mut rt);
        assert!(rt.state.settings_open, "{activation}");
        assert!(rt.state.phone_page().is_none());
        assert_eq!(rt.state.phone.as_ref().unwrap().keyboard, keyboard);
        rt.update(|d, tx| {
            d.close_settings();
            d.poll(d.clock + 1.0 / 60.0, tx);
        });
        settle_for_snapshot(&mut rt);
        assert_eq!(rt.state.phone_page(), Some(Page::Actions));
        no_input(&client);
    }
}

#[test]
fn phone_actions_cancel_and_disabled_rows_never_activate_or_type() {
    let (client, mut rt) = scene((320, 340), true, TEXT[1].1, true);
    focus(&mut rt, "phone-action-Settings");
    let (x, y) = rt.find("phone-action-Settings").unwrap();
    rt.touch(44, TouchPhase::Started, x, y, 1.0);
    settle_ticks(&mut rt);
    rt.touch(44, TouchPhase::Cancelled, x, y, 1.05);
    settle_for_snapshot(&mut rt);
    assert!(!rt.state.settings_open);
    assert_eq!(rt.state.phone_page(), Some(Page::Actions));
    rt.update(|d, tx| {
        d.connection.shown = None;
        tx.blur();
    });
    settle_for_snapshot(&mut rt);
    for key in [
        "phone-action-Find",
        "phone-action-SplitRight",
        "phone-action-SplitDown",
        "phone-action-RenameTab",
        "phone-action-CloseTerminal",
    ] {
        assert!(element(&rt, key).inert);
        assert!(!rt.accessibility_action(key, rune::a11y::Action::Click, None));
    }
    rt.key(crate::keys::plain(Key::Text("must not type".into())));
    rt.paste("must not paste");
    settle_for_snapshot(&mut rt);
    assert_eq!(rt.state.phone_page(), Some(Page::Actions));
    assert!(rt.state.connection.find.is_none());
    assert!(rt.state.pending.is_none());
    no_input(&client);
    tap(&mut rt, "phone-navigation-close", 2.0);
    settle_for_snapshot(&mut rt);
    assert!(rt.state.phone_page().is_none());
    no_input(&client);
}

#[test]
fn phone_actions_offline_dims_unsafe_server_mutations_and_guards_stale_taps() {
    let (client, mut rt) = scene((393, 852), false, TEXT[0].1, false);
    let local = [
        "phone-action-Find",
        "phone-action-RenameTab",
        "phone-action-RenameSession",
        "phone-action-Inbox",
        "phone-action-Machines",
        "phone-action-Settings",
        "phone-action-Galaxy",
        "phone-action-news",
        "phone-show-commands",
    ];
    rt.update(|d, _| {
        d.connection.status = phux_client_runtime::control::Status::Connecting;
        d.link.down_for(std::time::Duration::from_secs(5));
    });
    settle_for_snapshot(&mut rt);
    assert!(rt.state.offline());
    let unsafe_keys = [
        "phone-action-NewTerminal",
        "phone-action-NewSession",
        "phone-action-SplitRight",
        "phone-action-SplitDown",
        "phone-action-CloseTerminal",
        "phone-action-CloseTab",
        "phone-action-CloseSession",
    ];
    for key in unsafe_keys {
        assert!(element(&rt, key).inert, "{key} is unsafe offline");
        assert!(!rt.accessibility_action(key, rune::a11y::Action::Click, None));
    }
    for key in local {
        assert!(!element(&rt, key).inert, "{key} is safe offline");
    }
    let page = rt.state.phone_page();
    let _ = client.take_outbound();
    rt.update(|d, tx| {
        for action in [
            crate::keys::Shortcut::NewTerminal,
            crate::keys::Shortcut::NewSession,
            crate::keys::Shortcut::SplitRight,
            crate::keys::Shortcut::SplitDown,
            crate::keys::Shortcut::CloseTerminal,
            crate::keys::Shortcut::CloseTab,
            crate::keys::Shortcut::CloseSession,
        ] {
            d.phone_action(action, tx);
        }
    });
    assert!(
        client.take_outbound().is_empty(),
        "stale taps sent commands"
    );
    assert_eq!(rt.state.phone_page(), page);
    assert!(rt.state.pending.is_none());
    assert!(rt.state.connection.pending_splits.is_empty());
}

fn first_line(rt: &Runtime<Desk>, key: &str) -> f32 {
    let control = element(rt, key);
    let prefix = format!("{}/", control.path);
    let elements = rt.elements();
    let label = elements
        .iter()
        .find(|e| e.path.starts_with(&prefix) && e.text.is_some())
        .expect("the action's label");
    let icon = elements
        .iter()
        .find(|e| e.path.starts_with(&prefix) && e.role == "icon")
        .expect("the action's leading icon");
    let line = label.text_style.as_ref().unwrap().line_height;
    let text_center = label.rect[1] + line / 2.0;
    let icon_center = icon.rect[1] + icon.rect[3] / 2.0;
    assert!(
        (icon_center - text_center).abs() <= 0.5,
        "{key}: icon center {icon_center}, first-line center {text_center}, label {:?}",
        label.rect,
    );
    let space = &phux_design::tokens::SPACE;
    let height = (label.rect[3] + space.s1 + space.s1).max(space.touch_min);
    assert!((control.rect[3] - height).abs() <= 0.5, "{control:?}");
    let inset = (height - label.rect[3]) / 2.0;
    assert!((label.rect[1] - control.rect[1] - inset).abs() <= 0.5);
    text_center
}

fn unread_first_line(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| d.news.unread = true);
    focus(rt, "phone-action-news");
    let center = first_line(rt, "phone-action-news");
    let prefix = format!("{}/", element(rt, "phone-action-news").path);
    let dot_size = phux_design::tokens::SPACE.s2;
    let dot = rt
        .elements()
        .into_iter()
        .find(|e| {
            e.path.starts_with(&prefix)
                && (e.rect[2] - dot_size).abs() < f32::EPSILON
                && (e.rect[3] - dot_size).abs() < f32::EPSILON
        })
        .expect("the unread dot");
    assert!(
        (dot.rect[1] + dot.rect[3] / 2.0 - center).abs() <= 0.5,
        "{dot:?}"
    );
}

#[test]
fn phone_action_icons_follow_the_first_line_at_every_requested_text_size() {
    for (size, native) in SIZES {
        for category in [
            "XS",
            "S",
            "M",
            "L",
            "XL",
            "XXL",
            "XXXL",
            "AccessibilityM",
            "AccessibilityL",
            "AccessibilityXL",
            "AccessibilityXXL",
            "AccessibilityXXXL",
        ] {
            for light in [false, true] {
                let (client, mut rt) = scene(size, native, category, light);
                for key in ACTIONS {
                    focus(&mut rt, key);
                    first_line(&rt, key);
                }
                assert!(rt.find("phone-show-commands").is_some());
                for key in [
                    "phone-pane-picker",
                    "phone-show-keyboard",
                    "phone-show-composer",
                    "phone-show-commands",
                ] {
                    // A row with nothing to do here keeps its place, dimmed.
                    if rt.find(key).is_some() && !element(&rt, key).inert {
                        focus(&mut rt, key);
                        first_line(&rt, key);
                    }
                }
                unread_first_line(&mut rt);
                no_input(&client);
            }
        }
    }
}
