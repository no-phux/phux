//! A second host's colour choices stay associated with that host.
use super::*;

const REMOTE: &str = "studio — builds and reviews";
const FORMS: [(&str, (u32, u32), u32); 6] = [
    ("desktop", (1100, 720), 1),
    ("phone", (393, 852), 1),
    ("small", (320, 568), 1),
    ("phone", (393, 852), 2),
    ("native", (393, 480), 2),
    ("native-small", (320, 340), 2),
];

fn remote(form: &str, size: (u32, u32), dark: bool, scale: u32) -> Runtime<Desk> {
    let phone = form != "desktop";
    let mut rt = fixture(size, phone, dark, scale as f32);
    rt.update(|d, _| {
        d.machines.hosts.push(crate::machines::Host {
            name: REMOTE.into(),
            ssh: Some("user@studio".into()),
            ssh_only: false,
            paused: false,
        });
        d.machines.picking = Some(REMOTE.into());
        d.machines.field.replace_text("draft@computer");
        if form.starts_with("native") {
            d.native = Some(crate::mobile::Platform::test());
            d.phone.as_mut().unwrap().keyboard = true;
        }
    });
    settle_animations(&mut rt);
    rt
}

#[test]
fn machine_picker_host_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (form, size, scale) in FORMS {
        for (theme, dark) in [("light", false), ("dark", true)] {
            for large in [false, true] {
                let mut rt = remote(form, size, dark, scale);
                rt.update(|d, _| {
                    d.set_accessibility(
                        false,
                        if large {
                            "UICTContentSizeCategoryAccessibilityXXXL"
                        } else {
                            "UICTContentSizeCategoryL"
                        },
                    );
                });
                settle_animations(&mut rt);
                let mut renderer = rune::render::Renderer::new(
                    &gpu.device,
                    rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix(),
                );
                renderer.set_srgb_blend(true);
                let stem = format!("machine-picker-host-{form}-{theme}-large-{large}-{scale}x");
                let pixels = (size.0 * scale, size.1 * scale);
                save(gpu, &mut renderer, &mut rt, pixels, &stem);
                keyboard_focus(&mut rt, &format!("machine-swatch-{REMOTE}-auto"));
                save(
                    gpu,
                    &mut renderer,
                    &mut rt,
                    pixels,
                    &format!("{stem}-focused"),
                );
            }
        }
    }
}

#[test]
fn phone_palette_targets_align_with_and_belong_to_their_host() {
    for (form, size, scale) in FORMS.into_iter().filter(|(form, _, _)| *form != "desktop") {
        for large in [false, true] {
            let mut rt = remote(form, size, true, scale);
            rt.update(|d, _| {
                d.set_accessibility(
                    false,
                    if large {
                        "UICTContentSizeCategoryAccessibilityXXXL"
                    } else {
                        "UICTContentSizeCategoryL"
                    },
                );
            });
            settle_animations(&mut rt);
            for name in [LOCAL, REMOTE] {
                rt.update(|d, _| d.machines.picking = Some(name.into()));
                settle_animations(&mut rt);
                let group = crate::ui::element(&rt, &format!("machine-group-{name}"));
                assert!(!group.focusable, "decorative group is not another control");
                let colour = crate::ui::element(&rt, &format!("machine-color-{name}"));
                let first = crate::ui::element(&rt, &format!("machine-swatch-{name}-blue"));
                assert!(
                    (colour.rect[0] - first.rect[0]).abs() < 0.5,
                    "{form}, large={large}: {:?} vs {:?}",
                    colour.rect,
                    first.rect
                );
                for key in phux_config_core::host_color::PALETTE
                    .iter()
                    .map(|(id, _)| format!("machine-swatch-{name}-{id}"))
                    .chain(std::iter::once(format!("machine-swatch-{name}-auto")))
                {
                    keyboard_focus(&mut rt, &key);
                    let choice = crate::ui::element(&rt, &key);
                    let group = crate::ui::element(&rt, &format!("machine-group-{name}"));
                    assert!(choice.path.starts_with(&format!("{}/", group.path)));
                    assert!(choice.rect[2] >= 44.0 && choice.rect[3] >= 44.0);
                    assert_eq!(choice.rect, choice.visible, "{key} is fully revealed");
                    assert!(choice.focused && choice.focus_visible && !choice.inert);
                    enclosed(choice.rect, group.rect);
                    let [x, y, w, h] = choice.rect;
                    assert!(rt.contains(&key, x + w / 2.0, y + h / 2.0));
                }
            }
        }
    }
}

fn enclosed(inner: [f32; 4], outer: [f32; 4]) {
    for axis in [0, 1] {
        assert!(inner[axis] >= outer[axis] - 0.5, "{inner:?}, {outer:?}");
        assert!(
            inner[axis] + inner[axis + 2] <= outer[axis] + outer[axis + 2] + 0.5,
            "{inner:?}, {outer:?}"
        );
    }
}
