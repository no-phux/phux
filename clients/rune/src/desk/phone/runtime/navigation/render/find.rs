//! Search queries and whole controls beside the terminal, not over its text.
use super::*;

mod behavior;
mod empty;
mod recovery;

const SIZES: [((u32, u32), bool); 6] = [
    ((320, 568), false),
    ((393, 852), false),
    ((320, 478), true),
    ((393, 759), true),
    ((320, 340), true),
    ((393, 480), true),
];

fn scene(
    size: (u32, u32),
    native: bool,
    large: bool,
    light: bool,
) -> (std::sync::Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = detailed();
    let colors = terminal_colors(light);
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
        if native {
            d.native = Some(crate::mobile::Platform::test());
        }
        d.settings.theme = crate::theme::find(if light { "phux-light" } else { "phux" });
        d.set_accessibility(false, text_size(large));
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
    let gpu = crate::test_support::gpu();
    for (size, native) in SIZES {
        for large in [false, true] {
            for (appearance, light) in [("dark", false), ("light", true)] {
                frames(gpu, size, native, large, appearance, light);
            }
        }
    }
}

fn frames(
    gpu: &rune::render::Gpu,
    size: (u32, u32),
    native: bool,
    large: bool,
    appearance: &str,
    light: bool,
) {
    let (client, mut rt) = scene(size, native, large, light);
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
            rt.accessibility_action("phone-find-clear", rune::a11y::Action::Focus, None);
            settle_for_snapshot(&mut rt);
        }
        if state == "done-focused" {
            rt.accessibility_action("phone-find-done", rune::a11y::Action::Focus, None);
            settle_for_snapshot(&mut rt);
        }
        renderer.paint(
            &mut rt,
            (size.0 * 2, size.1 * 2),
            &format!(
                "terminal-find-{state}-{appearance}-large-{large}-native-{native}-{}x{}-2x",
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
            "{size:?} {native} {large} {appearance}: {frame:?}"
        );
    }
}
