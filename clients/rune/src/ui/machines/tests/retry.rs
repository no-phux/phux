//! Recovery actions remain whole in the Machines sheet, not off its edge.
use super::*;

const REMOTE: &str = "studio — builds and reviews";
const SIZES: [((u32, u32), bool); 4] = [
    ((320, 568), false),
    ((393, 852), false),
    ((320, 340), true),
    ((393, 480), true),
];

#[expect(
    clippy::fn_params_excessive_bools,
    reason = "one flag per axis of the review matrix"
)]
fn fixture(size: (u32, u32), native: bool, dark: bool, large: bool, remote: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::window().with_phone(true);
    desk.machines.open = true;
    desk.settings.theme = crate::theme::find(if dark { "phux-dark" } else { "phux-light" });
    desk.phone.as_mut().unwrap().keyboard = false;
    if native {
        desk.native = Some(crate::mobile::Platform::test());
    }
    desk.set_accessibility(
        false,
        if large {
            "UICTContentSizeCategoryAccessibilityXXXL"
        } else {
            "UICTContentSizeCategoryL"
        },
    );
    if remote {
        desk.machines.current = Some(REMOTE.into());
        desk.machines.hosts.push(crate::machines::Host {
            name: REMOTE.into(),
            ssh: Some("user@studio".into()),
            ssh_only: false,
            paused: false,
        });
        desk.machines.removing = Some(REMOTE.into());
    }
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (size.0 as f32, size.1 as f32),
        Env::new(dark, 2.0),
    );
    rt.set_system_reduced_motion(true);
    rt.set_srgb_blend(true);
    settle_animations(&mut rt);
    rt
}

fn complete(rt: &Runtime<Desk>, key: &str) {
    let e = crate::ui::element(rt, key);
    assert!(e.focused && e.focus_visible && !e.inert, "{e:?}");
    reachable(rt, key);
    for axis in [0, 1] {
        assert!(
            (e.rect[axis + 2] - e.visible[axis + 2]).abs() < 0.5,
            "{e:?}"
        );
    }
    let body = crate::ui::element(rt, "machines-body").visible;
    let ring = phux_design::tokens::SPACE.focus_ring;
    let clearance = ring.width + ring.offset;
    assert!(
        e.rect[1] - clearance >= body[1] && e.rect[1] + e.rect[3] + clearance <= body[1] + body[3],
        "focus ring outside body: {e:?}, {body:?}"
    );
    let elements = rt.elements();
    let labels: Vec<_> = elements
        .iter()
        .filter(|child| child.text.is_some() && child.path.starts_with(&format!("{}/", e.path)))
        .collect();
    assert!(!labels.is_empty(), "must check the actual {key} label");
    for child in labels {
        contained(child.rect, e.rect);
    }
}

fn contained(inner: [f32; 4], outer: [f32; 4]) {
    for axis in [0, 1] {
        assert!(
            inner[axis] >= outer[axis] - 0.5
                && inner[axis] + inner[axis + 2] <= outer[axis] + outer[axis + 2] + 0.5,
            "{inner:?} outside {outer:?}"
        );
    }
}

fn reachable(rt: &Runtime<Desk>, key: &str) {
    let e = crate::ui::element(rt, key);
    // Rune hits its presented, clipped rect, not the unscrolled layout target.
    assert!(e.rect[2] >= 44.0 && e.rect[3] >= 44.0, "{e:?}");
    contained(e.rect, crate::ui::element(rt, "machines-body").visible);
    for x in [0.5, e.rect[2] / 2.0, e.rect[2] - 0.5] {
        for y in [0.5, e.rect[3] / 2.0, e.rect[3] - 0.5] {
            assert!(rt.contains(key, e.rect[0] + x, e.rect[1] + y));
        }
    }
}

#[test]
fn phone_machine_recovery_actions_are_complete_after_keyboard_reveal() {
    for (size, native) in SIZES {
        for large in [false, true] {
            for dark in [false, true] {
                for remote in [false, true] {
                    let mut rt = fixture(size, native, dark, large, remote);
                    let mut actions =
                        vec!["machine-retry".to_owned(), format!("machine-works-{LOCAL}")];
                    if remote {
                        actions.extend([
                            format!("machine-works-{REMOTE}"),
                            format!("machine-pause-{REMOTE}"),
                            format!("machine-remove-yes-{REMOTE}"),
                            format!("machine-remove-no-{REMOTE}"),
                        ]);
                    }
                    for key in actions {
                        keyboard_focus(&mut rt, &key);
                        complete(&rt, &key);
                    }
                    if remote {
                        rt.update(|d, _| d.machines.removing = None);
                        settle_animations(&mut rt);
                        let key = format!("machine-remove-{REMOTE}");
                        keyboard_focus(&mut rt, &key);
                        complete(&rt, &key);
                    }
                }
            }
        }
    }
}

#[test]
fn machine_retry_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (size, native) in SIZES {
        for (theme, dark) in [("light", false), ("dark", true)] {
            for large in [false, true] {
                for remote in [false, true] {
                    let mut rt = fixture(size, native, dark, large, remote);
                    let mut renderer = rune::render::Renderer::new(
                        &gpu.device,
                        rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix(),
                    );
                    renderer.set_srgb_blend(true);
                    let stem = format!(
                        "machine-retry-{}x{}-native-{native}-{theme}-large-{large}-remote-{remote}-2x",
                        size.0, size.1
                    );
                    let pixels = (size.0 * 2, size.1 * 2);
                    save(gpu, &mut renderer, &mut rt, pixels, &stem);
                    keyboard_focus(&mut rt, "machine-retry");
                    save(
                        gpu,
                        &mut renderer,
                        &mut rt,
                        pixels,
                        &format!("{stem}-focused"),
                    );
                    if remote {
                        for (action, phase) in [("yes", "confirm"), ("no", "keep")] {
                            keyboard_focus(&mut rt, &format!("machine-remove-{action}-{REMOTE}"));
                            save(
                                gpu,
                                &mut renderer,
                                &mut rt,
                                pixels,
                                &format!("{stem}-{phase}"),
                            );
                        }
                        rt.update(|d, _| d.machines.removing = None);
                        settle_animations(&mut rt);
                        keyboard_focus(&mut rt, &format!("machine-remove-{REMOTE}"));
                        save(
                            gpu,
                            &mut renderer,
                            &mut rt,
                            pixels,
                            &format!("{stem}-remove"),
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn retry_touch_keyboard_and_accessibility_preserve_the_machine_and_draft() {
    for remote in [false, true] {
        retry_activations(remote);
    }
}

fn retry_activations(remote: bool) {
    for activation in ["touch", "keyboard", "accessibility", "cancel"] {
        let (client, mut rt) = crate::test_support::input_fixture();
        rt.set_viewport((320.0, 340.0), 2.0);
        rt.set_system_reduced_motion(true);
        rt.update(|d, _| {
            d.phone = Some(crate::desk::phone::Phone::default());
            d.phone.as_mut().unwrap().keyboard = false;
            d.native = Some(crate::mobile::Platform::test());
            d.machines.open = true;
            if remote {
                d.machines.current = Some(REMOTE.into());
                d.machines.hosts.push(crate::machines::Host {
                    name: REMOTE.into(),
                    ssh: Some("user@studio".into()),
                    ssh_only: false,
                    paused: false,
                });
                d.machines.removing = Some(REMOTE.into());
            }
            d.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
            d.machines.field.replace_text("draft@computer");
            d.link.incompatible = Some("retry observation".into());
            d.connection.status = phux_client_runtime::control::Status::Failed;
        });
        settle_animations(&mut rt);
        let current = rt.state.machines.current.clone();
        let hosts = rt.state.machines.hosts.clone();
        let removing = rt.state.machines.removing.clone();
        let layout = rt.state.connection.layout.clone();
        let shown = rt.state.connection.shown.as_ref().unwrap().resource.clone();
        if activation == "keyboard" || activation == "accessibility" {
            keyboard_focus(&mut rt, "machine-retry");
        } else {
            touch_reveal(&mut rt);
        }
        match activation {
            "touch" => press_retry(&mut rt, rune::TouchPhase::Ended),
            "keyboard" => {
                // Rune follows AppKit: Space activates a focused button;
                // Return belongs to the default button, rows and links.
                rt.key(crate::keys::plain(rune::Key::Text(" ".into())));
            }
            "accessibility" => {
                assert!(rt.accessibility_action(
                    "machine-retry",
                    rune::accesskit::Action::Click,
                    None
                ));
            }
            "cancel" => press_retry(&mut rt, rune::TouchPhase::Cancelled),
            _ => unreachable!(),
        }
        settle_animations(&mut rt);
        assert_eq!(
            rt.state.link.incompatible.is_some(),
            activation == "cancel",
            "{activation}, remote={remote}"
        );
        assert_eq!(rt.state.machines.current, current);
        assert_eq!(rt.state.machines.hosts, hosts);
        assert_eq!(rt.state.machines.removing, removing);
        assert_eq!(rt.state.connection.layout, layout);
        assert_eq!(rt.state.connection.shown.as_ref().unwrap().resource, shown);
        assert_eq!(rt.state.machines.field.text, "draft@computer");
        assert!(rt.state.machines.open);
        assert!(!rt.state.phone.as_ref().unwrap().keyboard);
        for bytes in client.take_outbound() {
            use phux_protocol::wire::frame::FrameKind;
            assert!(
                !matches!(
                    FrameKind::decode(&bytes).unwrap().0,
                    FrameKind::InputKey { .. }
                        | FrameKind::InputPaste { .. }
                        | FrameKind::InputMouse { .. }
                ),
                "{activation} must not reach the terminal"
            );
        }
    }
}

fn press_retry(rt: &mut Runtime<Desk>, phase: rune::TouchPhase) {
    let [x, y, w, h] = crate::ui::element(rt, "machine-retry").rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.touch(9, rune::TouchPhase::Started, x, y, 20.0);
    rt.frame(0.01);
    rt.touch(9, phase, x, y, 20.05);
}

#[expect(
    clippy::float_cmp,
    reason = "fully visible means the clip rect is the element rect"
)]
fn touch_reveal(rt: &mut Runtime<Desk>) {
    for swipe in 0..=10 {
        let action = crate::ui::element(rt, "machine-retry");
        let body = crate::ui::element(rt, "machines-body").visible;
        if action.rect == action.visible {
            reachable(rt, "machine-retry");
            return;
        }
        assert!(swipe < 10, "touch scrolling did not reveal Retry");
        let x = body[0] + body[2] / 2.0;
        let start = body[1] + body[3] * 0.8;
        let end = body[1] + body[3] * 0.2;
        let at = 3.0 + f64::from(swipe);
        rt.touch(1, rune::TouchPhase::Started, x, start, at);
        rt.touch(1, rune::TouchPhase::Moved, x, end, at + 0.1);
        rt.touch(1, rune::TouchPhase::Ended, x, end, at + 0.2);
        settle_animations(rt);
    }
}
