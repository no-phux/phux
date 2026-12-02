//! Search queries and whole controls beside the terminal, not over its text.
use super::*;

mod behavior;
mod empty;
mod recovery;

const SIZES: [((u32, u32), bool, bool); 8] = [
    ((320, 568), true, false),
    ((393, 852), true, false),
    ((320, 478), true, true),
    ((393, 759), true, true),
    ((320, 340), true, true),
    ((393, 480), true, true),
    ((640, 360), false, false),
    ((1100, 720), false, false),
];

fn scene(
    size: (u32, u32),
    phone: bool,
    native: bool,
    large: bool,
    light: bool,
) -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = fixture();
    detailed_inventory(&mut rt);
    let colors = if light {
        "\x1b]10;#202124\x07\x1b]11;#f5f6f8\x07"
    } else {
        "\x1b]10;#e2e3e8\x07\x1b]11;#141519\x07"
    };
    client
        .feed(phux_wire_fixtures::output(
            &ResourceId::local(1),
            1,
            format!("{colors}\x1b[2J\x1b[Hbuild: permission denied\r\nreview: permission denied\r\nready")
                .as_bytes(),
        ))
        .unwrap();
    rt.set_viewport((size.0 as f32, size.1 as f32), 2.0);
    rt.set_system_reduced_motion(true);
    rt.set_full_keyboard_access(true);
    rt.update(|d, tx| {
        if !phone {
            d.phone = None;
            d.settings.interface_size = if large { 140 } else { 100 };
        }
        if native {
            d.native = Some(crate::mobile::Platform::test());
        }
        d.settings.theme = crate::theme::find(if light { "phux-light" } else { "phux" });
        d.set_accessibility(
            false,
            if large {
                "UICTContentSizeCategoryAccessibilityXXXL"
            } else {
                "UICTContentSizeCategoryL"
            },
        );
        d.open_find();
        tx.instant();
    });
    settle_for_snapshot(&mut rt);
    (client, rt)
}

fn query(rt: &mut Runtime<Desk>, value: &str) {
    rt.update(|d, tx| {
        d.connection.find_query.replace_text(value);
        d.run_search();
        tx.instant();
    });
    settle_for_snapshot(rt);
}

#[test]
fn terminal_find_visual_review_frames() {
    let gpu = rune::render::Gpu::headless();
    for (size, phone, native) in SIZES {
        for large in [false, true] {
            for (appearance, light) in [("dark", false), ("light", true)] {
                frames(&gpu, size, phone, native, large, appearance, light);
            }
        }
    }
}

fn frames(
    gpu: &rune::render::Gpu,
    size: (u32, u32),
    phone: bool,
    native: bool,
    large: bool,
    appearance: &str,
    light: bool,
) {
    let (client, mut rt) = scene(size, phone, native, large, light);
    let mut renderer = app_renderer(gpu);
    for (state, value) in [
        ("empty", ""),
        ("matching", "permission denied"),
        ("no-match", "permission denied on staging"),
        ("recovery-focused", "permission denied on staging"),
        ("done-focused", "permission denied"),
    ] {
        query(&mut rt, value);
        if state == "recovery-focused" {
            // An attempted focus on the baseline, which has no Clear action.
            rt.accessibility_action(
                if phone {
                    "phone-find-clear"
                } else {
                    "find-close"
                },
                rune::accesskit::Action::Focus,
                None,
            );
            settle_for_snapshot(&mut rt);
        }
        if state == "done-focused" {
            // Keep the attempted focus on the baseline too, where the
            // phone controls are not yet keyboard focus targets.
            rt.accessibility_action(
                if phone {
                    "phone-find-done"
                } else {
                    "find-close"
                },
                rune::accesskit::Action::Focus,
                None,
            );
            settle_for_snapshot(&mut rt);
        }
        paint(
            gpu,
            &mut renderer,
            &mut rt,
            (size.0 * 2, size.1 * 2),
            &format!(
                "terminal-find-{state}-{appearance}-large-{large}-phone-{phone}-native-{native}-{}x{}-2x",
                size.0, size.1
            ),
        );
    }
    for bytes in client.take_outbound() {
        let frame = FrameKind::decode(&bytes).unwrap().0;
        assert!(
            !matches!(
                frame,
                FrameKind::InputKey { .. } | FrameKind::InputPaste { .. }
            ),
            "{size:?} {phone} {native} {large} {appearance}: {frame:?}"
        );
    }
}
