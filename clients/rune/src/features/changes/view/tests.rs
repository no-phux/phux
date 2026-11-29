//! The changes sheet painted over a real window: file rows on the tokens,
//! the diff on the `diff.*` roles. `RUNE_GALLERY_SNAP=DIR` writes
//! `DIR/overlay-changes-LOOK.png`.

use phux_protocol::checkout::{CheckoutArea, CheckoutDiff, CheckoutEntry, CheckoutStatus};
use rune::{Env, Runtime};

use super::super::presentation;
use crate::desk::Desk;
use crate::ui::element;

const SIZE: (f32, f32) = (1280.0, 800.0);
const RENAMED_FROM: &str = "clients/rune/src/ui/legacy/overlay_cases.rs";
const RENAMED_TO: &str = "clients/rune/src/ui/overlay/tests.rs";
use crate::test_support::SCALE;

fn entry(path: &str, code: &str, area: CheckoutArea) -> CheckoutEntry {
    CheckoutEntry {
        path: path.to_owned(),
        from: None,
        area,
        code: code.into(),
        added: Some(12),
        deleted: Some(3),
        binary: false,
    }
}

const PATCH: &str = "diff --git a/src/ui/overlay.rs b/src/ui/overlay.rs\n\
@@ -1,6 +1,7 @@\n \
//! What floats over the terminals\n\
-use rune::{Color, El};\n\
+use rune::{Edge, El};\n\
+use rune_kit::ToastRegion;\n \
\n \
pub fn toast() {}\n";

fn sheet(dark: bool) -> Runtime<Desk> {
    let mut rt = crate::test_support::runtime(
        crate::test_support::window(),
        crate::ui::view,
        SIZE,
        Env::new(dark, SCALE),
    );
    rt.on_key = Some(Desk::key);
    rt.frame(0.0);
    rt.update(|d, _| {
        let changes = &mut d.connection.changes;
        changes.open = true;
        changes.listing = Some(Ok(presentation::listing(&CheckoutStatus {
            branch: Some("design/c".into()),
            entries: vec![
                entry(
                    "clients/rune/src/ui/overlay.rs",
                    "M",
                    CheckoutArea::Unstaged,
                ),
                CheckoutEntry {
                    from: Some(RENAMED_FROM.into()),
                    ..entry(RENAMED_TO, "R", CheckoutArea::Staged)
                },
                entry("clients/rune/src/ui/old.rs", "D", CheckoutArea::Unstaged),
            ],
            ..CheckoutStatus::default()
        })));
        changes.diff = Some(Ok(presentation::diff(
            &CheckoutDiff {
                path: "clients/rune/src/ui/overlay.rs".into(),
                area: CheckoutArea::Unstaged,
                text: PATCH.into(),
                truncated: false,
                binary: false,
            },
            400,
        )));
    });
    for t in [0.0, 0.5, 1.0, 2.0] {
        rt.frame(t);
    }
    rt
}

#[test]
fn the_changes_sheet_paints_its_rows_and_diff_on_tokens() {
    let gpu = rune::render::Gpu::headless();
    for (tag, dark) in [("dark", true), ("light", false)] {
        let mut rt = sheet(dark);
        for key in [
            "changes",
            "changes-row-0",
            "changes-row-2",
            "changes-refresh",
        ] {
            assert!(rt.find(key).is_some(), "{key}");
        }
        let row = element(&rt, "changes-row-1");
        assert!(
            row.label
                .as_deref()
                .is_some_and(|l| l.contains("overlay/tests.rs")),
            "a row says its path, state and counts: {:?}",
            row.label
        );
        assert_eq!(element(&rt, "changes-refresh").role, "button");
        rt.set_srgb_blend(true);
        let (w, h) = ((SIZE.0 * SCALE) as u32, (SIZE.1 * SCALE) as u32);
        let pixels = crate::ui::offscreen_as_app(&gpu, &mut rt, (w, h));
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
        if let Some(dir) = std::env::var_os("RUNE_GALLERY_SNAP") {
            let dir = std::path::Path::new(&dir);
            std::fs::create_dir_all(dir).unwrap();
            let path = dir.join(format!("overlay-changes-{tag}.png"));
            rune::render::write_png(&path, w, h, &pixels).unwrap();
        }
    }
}

#[test]
fn changes_visual_review_frames() {
    let Some(out) = std::env::var_os("RUNE_NAVIGATION_SNAP") else {
        return;
    };
    let gpu = rune::render::Gpu::headless();
    for (width, height) in [(1100_u16, 720_u16), (640, 360)] {
        for (dark, theme) in [(true, "dark"), (false, "light")] {
            for mode in ["normal", "forced"] {
                let mut rt = sheet(dark);
                rt.set_viewport((f32::from(width), f32::from(height)), 2.0);
                rt.set_system_reduced_motion(true);
                rt.set_srgb_blend(true);
                if mode == "forced" {
                    rt.set_system_contrast(Some(crate::test_support::visual::forced_colors(dark)));
                }
                crate::test_support::server::settle(&mut rt);
                let size = (u32::from(width) * 2, u32::from(height) * 2);
                let pixels = crate::ui::offscreen_as_app(&gpu, &mut rt, size);
                let name = format!("workspace-changes-{theme}-{mode}-{width}x{height}-2x");
                crate::test_support::visual::write(
                    &std::path::Path::new(&out).join(format!("{name}.png")),
                    &rt,
                    size,
                    &pixels,
                    &name,
                );
            }
        }
    }
}

#[test]
fn a_narrow_forced_sheet_keeps_the_file_and_its_diff_readable() {
    let mut rt = sheet(true);
    let contrast = crate::test_support::visual::forced_colors(true);
    rt.set_system_reduced_motion(true);
    rt.set_system_contrast(Some(contrast));
    rt.set_viewport((640.0, 480.0), SCALE);
    rt.frame(0.0);

    let files = element(&rt, "changes-files");
    let diff = element(&rt, "changes-diff");
    assert!(files.visible[2] < 270.0);
    assert!(diff.visible[2] > files.visible[2]);

    let elements = rt.elements();
    let text = |words: &str| {
        elements
            .iter()
            .find(|e| e.text.as_deref() == Some(words))
            .unwrap_or_else(|| panic!("missing text: {words}"))
    };
    let filename = text("tests.rs");
    let directory = text("clients/rune/src/ui/overlay");
    assert!((filename.rect[0] - directory.rect[0]).abs() < 0.5);
    assert!(directory.rect[1] > filename.rect[1]);

    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    let chord = |c| rune::KeyEvent {
        key: rune::Key::Command(c),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    };
    rt.key(chord('a'));
    rt.frame(0.0);
    let selected = rt.selected_text().expect("the patch is selectable");
    assert!(selected.contains("-use rune::{Color, El};"));
    assert!(selected.contains("+use rune::{Edge, El};"));
    rt.key(chord('c'));
    rt.frame(0.0);
    assert_eq!(
        board.text().as_deref().map(String::as_str),
        Some(selected.as_str())
    );

    let rename = element(&rt, "changes-row-1");
    assert_eq!(rename.role, "option");
    assert_eq!(
        rename.label.as_deref(),
        Some(format!("{RENAMED_FROM} → {RENAMED_TO}, staged +12 −3").as_str())
    );
    let [x, y, w, h] = rename.visible;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);

    assert_eq!(rt.state.connection.changes.picked, 1);
    assert!(!element(&rt, "changes-row-0").item_selected);
    assert_eq!(
        element(&rt, "changes-diff-title").text.as_deref(),
        Some("tests.rs")
    );
    let elements = rt.elements();
    let picked = elements
        .iter()
        .position(|e| e.key.as_deref() == Some("changes-row-1") && e.item_selected)
        .expect("the renamed file is selected");
    assert!(
        elements.iter().any(|e| {
            e.parent == Some(picked)
                && e.fill == contrast.highlight
                && e.visible[2] > 0.0
                && e.visible[3] > 0.0
        }),
        "the picked row has a visible system Highlight cue when washes are off"
    );
}
