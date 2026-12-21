//! Review frames on disk. `RUNE_SNAP_DIR=DIR` writes each family's frames
//! under `DIR/<family>/`; without it every frame is still built and
//! painted, so a surface that stops drawing fails anyway. Review tests are
//! named `*_visual_review_frames`, and `just rune-snap DIR` runs them all.
//! `DIR` must be absolute and outside this checkout, so evidence is never
//! committed; [`super::review`] packages the reviewed families.

use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use crate::desk::Desk;

/// The one variable every review frame reads.
const SNAP_DIR: &str = "RUNE_SNAP_DIR";

/// `RUNE_SNAP_DIR`, checked once; every frame panics on a refused one.
fn root() -> Option<&'static Path> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        let dir = PathBuf::from(std::env::var_os(SNAP_DIR)?);
        if let Err(refusal) = outside_checkout(&dir) {
            panic!("{SNAP_DIR}: {refusal}");
        }
        Some(dir)
    })
    .as_deref()
}

/// The Git checkout this crate builds from.
pub(crate) fn checkout() -> PathBuf {
    resolve(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

/// `path` with its symlinks and `..` resolved, though its tail may not exist
/// yet: the nearest existing ancestor, canonical, then the rest.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    let Some((base, canonical)) = path
        .ancestors()
        .find_map(|base| Some((base, base.canonicalize().ok()?)))
    else {
        return path.to_path_buf();
    };
    let rest = path.strip_prefix(base).unwrap_or(path);
    rest.components().fold(canonical, |mut resolved, part| {
        match part {
            Component::ParentDir => _ = resolved.pop(),
            Component::Normal(name) => resolved.push(name),
            _ => {}
        }
        resolved
    })
}

/// Refuse a relative output, or one inside the Git checkout, where evidence
/// would be committed.
pub(crate) fn outside_checkout(dir: &Path) -> Result<(), String> {
    if !dir.is_absolute() {
        return Err(format!("output path must be absolute: {}", dir.display()));
    }
    let checkout = checkout();
    if resolve(dir).starts_with(&checkout) {
        return Err(format!(
            "output must be outside the Git worktree {}: {}",
            checkout.display(),
            dir.display()
        ));
    }
    Ok(())
}

/// Where `family`'s frames go, created, when `RUNE_SNAP_DIR` is set.
pub(crate) fn dir(family: &str) -> Option<PathBuf> {
    let dir = root()?.join(family);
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
    let dark = rt
        .state
        .settings
        .theme
        .map_or_else(|| rt.env().system_dark, |theme| theme.dark);
    let theme = if dark { "dark" } else { "light" };
    write_tree(path, rt, (size, pixels), scenario, theme);
}

/// [`write`] for any view's runtime, whose `theme` the exporter names.
pub(crate) fn write_tree<S>(
    path: &Path,
    rt: &rune::Runtime<S>,
    (size, pixels): ((u32, u32), &[u8]),
    scenario: &str,
    theme: &str,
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
    let accessibility: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("the accessibility tree is JSON");
    let tree = serde_json::json!({
        "schema": 1,
        "projection": "ordered geometry, focus, text and accessibility; not Rune's private trace format",
        "viewport": [rt.viewport().0, rt.viewport().1],
        "scenario": scenario,
        "theme": theme,
        "scale": rt.env().scale, "pixels": [size.0, size.1],
        "elements": elements, "accessibility": accessibility,
    });
    let json = serde_json::to_vec_pretty(&tree).expect("the projection serializes");
    std::fs::write(path.with_extension("json"), json).expect("the frame's projection");
}

#[test]
fn snapshot_output_stays_outside_the_checkout() {
    let inside = checkout().join("clients/rune/no-such-snap/frames");
    assert!(outside_checkout(Path::new("relative/frames")).is_err());
    let refusal = outside_checkout(&inside).expect_err("inside the checkout");
    assert!(refusal.contains("outside the Git worktree"), "{refusal}");
    let back_in = checkout().join("no-such-dir/../clients/rune/frames");
    assert!(
        outside_checkout(&back_in).is_err(),
        "`..` cannot leave and re-enter"
    );
    let scratch = tempfile::TempDir::new().expect("a scratch directory");
    assert_eq!(outside_checkout(&scratch.path().join("before")), Ok(()));
    assert!(!inside.exists(), "checking creates nothing");
}
