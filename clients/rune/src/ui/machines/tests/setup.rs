//! The setup field stays editable while its primary action is unavailable.
use super::*;
use crate::test_support::{assert_no_typing, input_fixture};

const READY: &str = "builder@mini";
const PENDING: &str = "Setting up builder@mini…";
const FORMS: [(&str, (u32, u32), u32); 6] = [
    ("desktop", (1100, 720), 1),
    ("desktop-min", (640, 360), 1),
    ("phone", (393, 852), 1),
    ("small", (320, 568), 1),
    ("native-keyboard", (393, 480), 2),
    ("native-small-keyboard", (320, 340), 2),
];

fn setup(form: &str, size: (u32, u32), dark: bool, scale: u32) -> Runtime<Desk> {
    let (_, mut rt) = input_fixture();
    rt.set_viewport((size.0 as f32, size.1 as f32), scale as f32);
    rt.set_srgb_blend(true);
    rt.set_system_reduced_motion(true);
    rt.update(|d, _| {
        d.machines.open = true;
        // The actual callback stops at the missing-CLI error, never at SSH.
        d.machines.phux = None;
        d.settings.theme = crate::theme::find(if dark { "phux-dark" } else { "phux-light" });
        if !form.starts_with("desktop") {
            d.phone = Some(crate::desk::phone::Phone::default());
            d.phone.as_mut().unwrap().keyboard = false;
        }
        if form.starts_with("native") {
            d.native = Some(crate::mobile::Platform::test());
            d.phone.as_mut().unwrap().keyboard = true;
            d.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
        }
    });
    settle_animations(&mut rt);
    keyboard_focus(&mut rt, "machine-field");
    rt
}

fn action_node(node: &rune::rune_json::Value) -> Option<&rune::rune_json::Value> {
    if node["key"] == "machine-add" {
        return Some(node);
    }
    node["children"].as_array()?.iter().find_map(action_node)
}

fn disabled(rt: &Runtime<Desk>) {
    let action = crate::ui::element(rt, "machine-add");
    assert!(!action.focusable, "disabled Set up is not a Tab stop");
    assert!(action.visible[2] > 0.0 && action.visible[3] > 0.0);
    let tree = rt.accessibility_json();
    let node = action_node(&tree).unwrap();
    assert_eq!(node["name"], "Set up");
    assert!(
        node["states"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "disabled")
    );
    // Rune retains the harmless reveal action even for a disabled control;
    // it must not offer Click, Focus or editing actions.
    assert!(
        node["actions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|action| action == "scroll-into-view")
    );
}

fn same_geometry(before: [f32; 4], after: [f32; 4]) {
    for (a, b) in before.into_iter().zip(after) {
        assert!((a - b).abs() < 0.5, "{before:?} moved to {after:?}");
    }
}

fn activate(rt: &mut Runtime<Desk>, route: &str, enabled: bool) {
    let (x, y) = rt.find("machine-add").unwrap();
    match route {
        "pointer" => {
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.frame(0.01);
            rt.pointer_up(x, y);
        }
        "touch" => crate::test_support::drive::tap(rt, "machine-add", 2.0),
        "accessibility" => {
            assert_eq!(
                rt.accessibility_action("machine-add", rune::a11y::Action::Click, None),
                enabled
            );
        }
        "return" => rt.key(crate::keys::plain(rune::Key::Enter)),
        "native-return" => native_return(rt),
        _ => unreachable!(),
    }
    settle_animations(rt);
}

fn native_return(rt: &mut Runtime<Desk>) {
    use crate::desk::native_input::{Action, Bridge, Operation};
    let mut bridge = Bridge::default();
    let snapshot = bridge.snapshot(rt);
    assert!(snapshot.wanted && snapshot.kind == "field");
    assert_eq!(snapshot.text, rt.state.machines.field.text);
    assert!(
        bridge
            .apply(
                rt,
                Operation {
                    token: snapshot.token,
                    revision: snapshot.revision,
                    action: Action::Key {
                        name: "Enter".into(),
                        ctrl: false,
                        alt: false,
                        shift: false,
                        command: false,
                    },
                },
            )
            .unwrap()
    );
}

#[test]
fn unavailable_setup_never_submits_or_takes_the_field_or_terminal() {
    for (form, size, scale) in FORMS {
        for (draft, pending) in [("", false), (" \t\u{2003} ", false), (READY, true)] {
            for route in [
                "pointer",
                "touch",
                "accessibility",
                "return",
                "native-return",
            ] {
                let mut rt = setup(form, size, true, scale);
                rt.update(|d, _| {
                    d.machines.field.replace_text(draft);
                    d.machines.field.set_selection(0, draft.len());
                    d.machines.adding = pending.then(|| PENDING.to_owned());
                    d.machines.outcome = Some(Ok("Previous setup retained.".into()));
                    d.machines.error = Some("Previous refusal retained.".into());
                });
                settle_animations(&mut rt);
                keyboard_focus(&mut rt, "machine-field");
                disabled(&rt);
                let client = rt.state.connection.client.as_ref().unwrap().clone();
                let _ = client.take_outbound();
                let field = rt.state.machines.field.clone();
                let adding = rt.state.machines.adding.clone();
                let outcome = rt.state.machines.outcome.clone();
                let error = rt.state.machines.error.clone();
                let hosts = rt.state.machines.hosts.clone();
                let current = rt.state.machines.current.clone();
                let layout = rt.state.connection.layout.clone();
                let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
                let field_rect = crate::ui::element(&rt, "machine-field").rect;
                let action_rect = crate::ui::element(&rt, "machine-add").rect;
                let keyboard = rt.state.phone.as_ref().map(|p| p.keyboard);
                activate(&mut rt, route, false);
                assert_eq!(rt.state.machines.error, error, "{form}: {route}: {draft:?}");
                assert_eq!(rt.state.machines.field, field, "{form}: {route}");
                assert!(crate::ui::element(&rt, "machine-field").focused);
                assert_eq!(rt.state.machines.adding, adding);
                assert_eq!(rt.state.machines.outcome, outcome);
                assert_eq!(rt.state.machines.hosts, hosts);
                assert_eq!(rt.state.machines.current, current);
                assert_eq!(rt.state.connection.layout, layout);
                assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
                assert!(std::sync::Arc::ptr_eq(
                    rt.state.connection.client.as_ref().unwrap(),
                    &client
                ));
                assert_eq!(rt.state.phone.as_ref().map(|p| p.keyboard), keyboard);
                assert!(rt.state.machines.open);
                same_geometry(field_rect, crate::ui::element(&rt, "machine-field").rect);
                same_geometry(action_rect, crate::ui::element(&rt, "machine-add").rect);
                let (x, y) = rt.find("machine-field").unwrap();
                assert!(rt.contains("machine-field", x, y));
                assert_no_typing(&client);
                rt.key(crate::keys::plain(rune::Key::Tab));
                settle_animations(&mut rt);
                assert!(!crate::ui::element(&rt, "machine-add").focused);
                assert_no_typing(&client);
            }
        }
    }
}

#[test]
fn ready_setup_reaches_the_real_callback_without_ssh() {
    for route in [
        "pointer",
        "touch",
        "accessibility",
        "return",
        "native-return",
    ] {
        let mut rt = setup("desktop", (1100, 720), true, 1);
        let client = rt.state.connection.client.as_ref().unwrap().clone();
        let layout = rt.state.connection.layout.clone();
        let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
        rt.key(crate::keys::plain(rune::Key::Text(READY.into())));
        settle_animations(&mut rt);
        assert_eq!(rt.state.machines.field.text, READY);
        assert!(crate::ui::element(&rt, "machine-add").focusable);
        rt.key(crate::keys::plain(rune::Key::Tab));
        settle_animations(&mut rt);
        assert!(crate::ui::element(&rt, "machine-add").focused);
        keyboard_focus(&mut rt, "machine-field");
        let _ = client.take_outbound();
        activate(&mut rt, route, true);
        assert_eq!(
            rt.state.machines.error.as_deref(),
            Some("Install the phux CLI to add a host."),
            "{route}"
        );
        assert!(rt.state.machines.phux.is_none());
        assert!(rt.state.machines.adding.is_none());
        assert_eq!(rt.state.machines.field.text, READY);
        assert_eq!(rt.state.connection.layout, layout);
        assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
        assert_no_typing(&client);
    }
}

#[test]
fn editing_to_ready_and_back_restores_disabled_without_moving_the_controls() {
    for (form, size, scale) in FORMS {
        let mut rt = setup(form, size, false, scale);
        disabled(&rt);
        let field = crate::ui::element(&rt, "machine-field").rect;
        let action = crate::ui::element(&rt, "machine-add").rect;
        rt.key(crate::keys::plain(rune::Key::Text(READY.into())));
        settle_animations(&mut rt);
        assert!(crate::ui::element(&rt, "machine-add").focusable);
        same_geometry(field, crate::ui::element(&rt, "machine-field").rect);
        same_geometry(action, crate::ui::element(&rt, "machine-add").rect);
        rt.key(crate::keys::plain(rune::Key::Command('a')));
        rt.key(crate::keys::plain(rune::Key::Backspace));
        settle_animations(&mut rt);
        assert!(rt.state.machines.field.text.is_empty());
        disabled(&rt);
        assert!(crate::ui::element(&rt, "machine-field").focused);
        same_geometry(field, crate::ui::element(&rt, "machine-field").rect);
        same_geometry(action, crate::ui::element(&rt, "machine-add").rect);
        crate::test_support::no_terminal_input(&rt.state);
    }
}

#[test]
fn large_phone_setup_gives_the_address_the_full_measure() {
    for (form, size, scale) in FORMS {
        let rt = setup(form, size, true, scale);
        let field = crate::ui::element(&rt, "machine-field").rect;
        let action = crate::ui::element(&rt, "machine-add").rect;
        if form.starts_with("native") {
            full_measure(&rt);
        } else {
            assert!(
                (field[1] + field[3] / 2.0 - action[1] - action[3] / 2.0).abs() < 0.5,
                "ordinary phone and desktop keep their compact line"
            );
        }
    }
}

fn full_measure(rt: &Runtime<Desk>) {
    let field = crate::ui::element(rt, "machine-field");
    let action = crate::ui::element(rt, "machine-add").rect;
    let body = crate::ui::element(rt, "machines-body");
    let parent = field.path.rsplit_once('/').unwrap().0;
    let frame = rt
        .elements()
        .into_iter()
        .find(|e| e.path == parent)
        .unwrap()
        .rect;
    let margin = crate::ui::tokens::phone::page_margin();
    assert!(
        (frame[0] - body.rect[0] - margin).abs() < 0.5
            && (frame[2] - body.rect[2] + margin + margin).abs() < 0.5,
        "the address frame gets the full measure: {frame:?}, {body:?}"
    );
    let left = field.rect[0] - body.rect[0];
    let right = body.rect[0] + body.rect[2] - field.rect[0] - field.rect[2];
    assert!((left - right).abs() < 0.5, "{field:?}");
    assert!(
        action[1] >= field.rect[1] + field.rect[3],
        "Set up follows the address: {field:?}, {action:?}"
    );
    // The actual focus/keyboard lifecycle reveals both controls without
    // any test-side scroll, including the unavailable action.
    for rect in [field.rect, action] {
        for axis in [0, 1] {
            assert!(
                rect[axis] >= body.visible[axis] - 0.5
                    && rect[axis] + rect[axis + 2]
                        <= body.visible[axis] + body.visible[axis + 2] + 0.5,
                "the whole form stays visible: {rect:?}, {body:?}"
            );
        }
    }
}

#[test]
fn large_phone_setup_keeps_the_draft_and_action_when_the_keyboard_room_changes() {
    for (form, initial, rooms) in [
        (
            "native-keyboard",
            (393, 759),
            [(393.0, 480.0), (320.0, 340.0), (393.0, 759.0)],
        ),
        (
            "phone",
            (393, 852),
            [(393.0, 852.0), (320.0, 568.0), (393.0, 852.0)],
        ),
    ] {
        let mut rt = setup(form, initial, false, 2);
        rt.update(|d, _| {
            d.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
            d.phone.as_mut().unwrap().keyboard = true;
            d.machines.field.replace_text(READY);
        });
        settle_animations(&mut rt);
        keyboard_focus(&mut rt, "machine-field");
        let client = rt.state.connection.client.as_ref().unwrap().clone();
        let _ = client.take_outbound();
        for size in rooms {
            rt.set_viewport(size, 2.0);
            settle_animations(&mut rt);
            full_measure(&rt);
            assert!(crate::ui::element(&rt, "machine-field").focused);
            assert_eq!(rt.state.machines.field.text, READY);
            assert!(rt.state.machines.adding.is_none());
            assert_no_typing(&client);
        }
    }
}

#[test]
fn leaving_large_phone_setup_restores_the_reading_fade_clearance() {
    let mut rt = setup("native-small-keyboard", (320, 340), true, 2);
    rt.update(|d, _| {
        d.machines.field.replace_text(READY);
        d.machines.picking = Some(LOCAL.to_owned());
    });
    settle_animations(&mut rt);
    keyboard_focus(&mut rt, "machine-field");
    full_measure(&rt);
    let auto = format!("machine-swatch-{LOCAL}-auto");
    rt.key(rune::KeyEvent {
        key: rune::Key::Tab,
        mods: rune::Mods {
            shift: true,
            ..rune::Mods::default()
        },
    });
    settle_animations(&mut rt);
    let auto = crate::ui::element(&rt, &auto);
    let body = crate::ui::element(&rt, "machines-body");
    let clearance = body.rect[1] + body.rect[3] - auto.rect[1] - auto.rect[3];
    assert!(
        clearance >= phux_design::tokens::SPACE.s6,
        "{auto:?}, {body:?}"
    );
    assert_eq!(auto.rect, auto.visible);
    assert!(auto.focused && auto.focus_visible);
    rt.key(crate::keys::plain(rune::Key::Tab));
    settle_animations(&mut rt);
    full_measure(&rt);
    assert!(crate::ui::element(&rt, "machine-field").focused);
    assert_eq!(rt.state.machines.field.text, READY);
    let field = crate::ui::element(&rt, "machine-field").rect;
    let action = crate::ui::element(&rt, "machine-add").rect;
    rt.key(crate::keys::plain(rune::Key::Text("x".into())));
    settle_animations(&mut rt);
    full_measure(&rt);
    same_geometry(field, crate::ui::element(&rt, "machine-field").rect);
    same_geometry(action, crate::ui::element(&rt, "machine-add").rect);
    assert_eq!(rt.state.machines.field.text, format!("{READY}x"));
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn machine_setup_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (form, size, scale) in FORMS {
        for (theme, dark) in [("light", false), ("dark", true)] {
            let mut rt = setup(form, size, dark, scale);
            let mut renderer = rune::render::Renderer::new(
                &gpu.device,
                rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix(),
            );
            renderer.set_srgb_blend(true);
            for (state, draft, pending) in [
                ("empty", "", false),
                ("ready", READY, false),
                ("pending", READY, true),
            ] {
                rt.update(|d, _| {
                    d.machines.field.replace_text(draft);
                    d.machines.adding = pending.then(|| PENDING.to_owned());
                });
                settle_animations(&mut rt);
                keyboard_focus(&mut rt, "machine-field");
                let stem = format!("machine-setup-{form}-{state}-{theme}-{scale}x");
                save(
                    gpu,
                    &mut renderer,
                    &mut rt,
                    (size.0 * scale, size.1 * scale),
                    &stem,
                );
            }
        }
    }
}
