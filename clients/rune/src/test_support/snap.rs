//! Review frames on disk. `RUNE_SNAP_DIR=DIR` writes each family's frames
//! under `DIR/<family>/`; without it every frame is still built and
//! painted, so a surface that stops drawing fails anyway. Review tests are
//! named `*_visual_review_frames`, and `just rune-snap DIR` runs them all.

use std::path::{Path, PathBuf};

use crate::desk::Desk;

/// The one variable every review frame reads.
const SNAP_DIR: &str = "RUNE_SNAP_DIR";

/// Where `family`'s frames go, created, when `RUNE_SNAP_DIR` is set.
pub(crate) fn dir(family: &str) -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os(SNAP_DIR)?).join(family);
    std::fs::create_dir_all(&dir).expect("the snapshot directory");
    Some(dir)
}

/// Write `pixels`, `size` big, as `family/<name>.png`.
pub(crate) fn png(family: &str, name: &str, size: (u32, u32), pixels: &[u8]) {
    if let Some(dir) = dir(family) {
        let path = dir.join(format!("{name}.png"));
        rune::render::write_png(&path, size.0, size.1, pixels).expect("the frame's PNG");
    }
}

/// Write `pixels` as `family/<name>.png` beside `<name>.json`, the frame's
/// projection for review (see [`write`]).
pub(crate) fn frame(
    family: &str,
    name: &str,
    rt: &rune::Runtime<Desk>,
    size: (u32, u32),
    pixels: &[u8],
    scenario: &str,
) {
    if let Some(dir) = dir(family) {
        write(&dir.join(format!("{name}.png")), rt, size, pixels, scenario);
    }
}

/// Export pixels and an explicitly scoped geometry/focus/accessibility
/// projection. Keep ordered elements; keyed maps lose rows.
pub(crate) fn write(
    path: &Path,
    rt: &rune::Runtime<Desk>,
    size: (u32, u32),
    pixels: &[u8],
    scenario: &str,
) {
    rune::render::write_png(path, size.0, size.1, pixels).expect("the frame's PNG");
    let elements: Vec<_> = rt
        .elements()
        .into_iter()
        .map(|e| {
            serde_json::json!({
                "path": e.path, "key": e.key, "parent": e.parent,
                "rect": e.rect, "visible": e.visible, "target": e.target,
                "role": e.role, "label": e.label, "text": e.text, "help": e.help,
                "focused": e.focused, "focusable": e.focusable,
                "focusVisible": e.focus_visible, "inert": e.inert,
                "caret": e.caret, "editRange": e.edit_range,
                "opacity": e.opacity, "scale": e.scale, "exiting": e.exiting,
            })
        })
        .collect();
    let dark = rt
        .state
        .settings
        .theme
        .map_or(rt.env.system_dark, |theme| theme.dark);
    let tree = serde_json::json!({
        "schema": 1,
        "projection": "ordered geometry, focus, text and accessibility; not Rune's private trace format",
        "viewport": [rt.viewport.0, rt.viewport.1],
        "scenario": scenario,
        "theme": if dark { "dark" } else { "light" },
        "scale": rt.env.scale, "pixels": [size.0, size.1],
        "elements": elements, "accessibility": rt.accessibility_json(),
    });
    let json = serde_json::to_vec_pretty(&tree).expect("the projection serializes");
    std::fs::write(path.with_extension("json"), json).expect("the frame's projection");
}
