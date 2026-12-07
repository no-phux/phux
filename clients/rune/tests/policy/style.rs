//! The raw-style-literal ratchet (docs/design-language.md).
//!
//! Views style with tokens (src/ui/tokens.rs). This finds the raw literals
//! that bypass them -- radii, blur, opacity, springs, spacing and sizes,
//! type, borders, colours, and local style constants -- outside the owner
//! paths (where tokens are defined) and the illustration art. A file that
//! calls itself illustration (`HEADER`) outside the art paths still takes
//! its radii and padding from tokens: its buttons and chips are chrome.
//! Any one fails, named by file and line with the token to use instead.

mod scan;

use std::path::Path;

use scan::{Kind, find};

/// A file that opens with this (in its first 2000 bytes) is illustration art.
const HEADER: &str = "style-literals: illustration";

/// Local style constants, tables and struct updates are a view's bypass;
/// elsewhere (gesture slop, font size limits, timing) a constant is not style.
const VIEWS: &[&str] = &["src/ui.rs", "src/ui/", "src/features/"];

/// Where literals are legal: the token definitions, and the terminal's own
/// drawing (`src/grid*`: cell geometry, the cursor and SGR underlines are VT
/// content, not chrome).
const OWNERS: &[&str] = &[
    "src/ui/tokens.rs",
    "src/ui/tokens/",
    "src/theme.rs",
    "src/theme/",
    "src/grid.rs",
    "src/grid/",
];

/// Illustration art: scenes, their painters and the onboarding windows.
const ART: &[&str] = &[
    "src/galaxy.rs",
    "src/galaxy/",
    "src/ui/galaxy/",
    "src/ui/onboarding/look.rs",
];

/// Test fixtures lay out at whatever size the case needs.
pub(super) fn is_test(rel: &str) -> bool {
    let (dirs, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let in_tests = dirs
        .split('/')
        .any(|dir| dir == "tests" || dir.ends_with("_tests") || TEST_MODULES.contains(&dir));
    let stem = name.strip_suffix(".rs").unwrap_or(name);
    in_tests || name == "tests.rs" || TEST_MODULES.contains(&stem) || name.ends_with("_tests.rs")
}

/// The modules `src/lib.rs` declares only under `#[cfg(test)]`: their files
/// and folders are test code wherever they sit.
const TEST_MODULES: [&str; 2] = ["test_support", "motion_gate"];

fn exempt(rel: &str) -> bool {
    [OWNERS, ART]
        .iter()
        .any(|paths| paths.iter().any(|p| rel.starts_with(p)))
        || is_test(rel)
}

/// Whether `text` opens with the illustration [`HEADER`].
fn illustration(text: &str) -> bool {
    let head = text
        .char_indices()
        .nth(2000)
        .map_or(text, |(end, _)| &text[..end]);
    head.contains(HEADER)
}

/// The raw literals in `text` at `rel`; local style constants, tables and
/// struct updates count only in a view (`rel` of `None` counts as one).
fn literals(text: &str, rel: Option<&str>) -> Vec<(Kind, usize)> {
    let view = rel.is_none_or(|rel| VIEWS.iter().any(|v| rel.starts_with(v)));
    let art = illustration(text);
    find(text)
        .into_iter()
        .filter(|(kind, _)| view || !kind.view_only())
        .filter(|(kind, _)| !art || kind.chrome())
        .collect()
}

/// Every `.rs` file under `dir`, relative to `root`, sorted.
pub(super) fn sources(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let entries =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("listing {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            sources(root, &path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let rel = path.strip_prefix(root).expect("under the client");
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// `src/x.rs:12: raw radius `.radius(7` -- use tokens.radius.*` for each
/// literal in every scanned file.
fn problems(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    sources(root, &root.join("src"), &mut files);
    files.sort();
    let mut problems = Vec::new();
    for rel in files {
        let text = super::read(&root.join(&rel));
        if exempt(&rel) {
            continue;
        }
        for (kind, at) in literals(&text, Some(&rel)) {
            let line = text[..at].matches('\n').count() + 1;
            let source = text[at..].lines().next().unwrap_or_default();
            let snippet: String = source.chars().take(48).collect();
            problems.push(format!(
                "{rel}:{line}: raw {} `{snippet}` -- {}",
                kind.name(),
                kind.advice()
            ));
        }
    }
    problems
}

#[test]
fn no_raw_style_literal_outside_owner_and_art_paths() {
    let problems = problems(super::rune());
    assert!(
        problems.is_empty(),
        "{} raw style literal(s) bypass the tokens (src/ui/tokens.rs; \
         see docs/design-language.md):\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}

#[test]
fn the_rune_clippy_config_copies_the_roots_keys() {
    // Clippy reads the nearest clippy.toml and does not merge, so the
    // client's copy must say what the root's does. Rune bans more
    // methods than the root, so its list need only contain the root's.
    let root = super::toml(&super::repo().join("clippy.toml"));
    let rune = super::toml(&super::rune().join("clippy.toml"));
    assert!(!root.is_empty(), "the root clippy.toml has no keys");
    for (key, value) in &root {
        if let (toml::Value::Array(banned), Some(toml::Value::Array(also))) =
            (value, rune.get(key).filter(|_| key == "disallowed-methods"))
        {
            for ban in banned {
                assert!(
                    also.contains(ban),
                    "clients/rune/clippy.toml must keep the root's `{key}` entry {ban}"
                );
            }
            continue;
        }
        assert_eq!(
            rune.get(key),
            Some(value),
            "clients/rune/clippy.toml must copy the root clippy.toml's `{key}`"
        );
    }
}

fn count(snippet: &str, rel: Option<&str>) -> usize {
    literals(snippet, rel).len()
}

#[test]
fn each_form_counts() {
    for snippet in [
        ".radius(7.0)",
        ".backdrop_blur(18.0)",
        ".opacity(0.5)",
        ".layer_opacity(.4)",
        "Spring::new(0.2, 0.0)",
        "Transition::scale(0.97)",
        ".px(14.0)",
        ".size(26.0, 26.0)",
        ".lh(16.0)",
        "TextStyle { size: 12.0, ..k.ty.ui }",
        ".border(1.0, c)",
        "0x1e1f22",
        "Color { r: 0.1, g: 0.2, b: 0.3, a: 1.0 }",
        "const R: f32 = 7.0;",
        ".fill(Color { a: alpha, ..tint })",
        "TextStyle { weight: 600.0, ..t.ty.label }",
        "TextStyle { family: MONO, ..t.ty.caption }",
        "s.s4 * 13.0",
        "t.space.s16 * 3.0",
        "const G: Geometry = Geometry { sheet_w: 420.0 };",
    ] {
        assert_eq!(count(snippet, None), 1, "{snippet}");
    }
}

#[test]
fn a_view_table_counts_each_numeric_field() {
    let table = "const G: Geometry = Geometry {\n    a: 1.0,\n    b: SPACE.s3,\n    c: 0.8,\n};";
    assert_eq!(count(table, None), 2);
    assert_eq!(count(table, Some("src/desk/touch.rs")), 0);
}

#[test]
fn struct_updates_count_only_in_a_view() {
    let update = "Color { a: alpha, ..tint }";
    assert_eq!(count(update, Some("src/ui/sidebar.rs")), 1);
    assert_eq!(count(update, Some("src/grid/cursor.rs")), 0);
}

#[test]
fn tokens_zero_and_comments_do_not_count() {
    for snippet in [
        ".radius(t.radius.sm)",
        ".px(t.space.row_inset_x)",
        ".min_w(0.0)",
        ".w(0.0)",
        "// .radius(7.0) in a comment",
        "const MAX: usize = 4;",
        "const GAP: f32 = SPACE.s3;",
        "t.alpha(tint, alpha)",
        "t.ty.label.semibold()",
        "s.touch_min / 2.0",
        "0x1e1f22ff",
    ] {
        assert_eq!(count(snippet, None), 0, "{snippet}");
    }
}

#[test]
fn a_constant_outside_a_view_is_not_style() {
    assert_eq!(
        count("const SLOP: f32 = 8.0;", Some("src/desk/touch.rs")),
        0
    );
    assert_eq!(count("const R: f32 = 7.0;", Some("src/ui/sidebar.rs")), 1);
    assert_eq!(count(".radius(7.0)", Some("src/desk/touch.rs")), 1);
}

#[test]
fn owner_art_and_test_paths_are_exempt() {
    for rel in [
        "src/ui/tokens.rs",
        "src/ui/tokens/kit.rs",
        "src/theme/builtin.rs",
        "src/galaxy.rs",
        "src/ui/galaxy/sky.rs",
        "src/grid.rs",
        "src/ui/sidebar/tests.rs",
        "src/ui/gallery_tests/fixture.rs",
    ] {
        assert!(exempt(rel), "{rel}");
    }
    assert!(!exempt("src/ui/sidebar.rs"));
}

#[test]
fn illustration_keeps_only_its_chrome_on_tokens() {
    let art = "//! style-literals: illustration\nfn f() {\n    el.w(120.0).fill(0x1e1f22ff)\n}\n";
    assert_eq!(count(art, Some("src/ui/x.rs")), 0, "its drawing is its own");
    for chrome in [".radius(6.0)", ".px(8.0)", ".py(5.0)", ".pt(40.0)"] {
        let text = format!("//! style-literals: illustration\nfn f() {{ el{chrome} }}\n");
        assert_eq!(count(&text, Some("src/ui/x.rs")), 1, "{chrome}");
    }
}

#[test]
fn a_literal_is_named_by_line_with_its_token() {
    let root = std::env::temp_dir().join(format!("rune-style-literals-{}", std::process::id()));
    let ui = root.join("src/ui");
    std::fs::create_dir_all(&ui).expect("a scratch tree");
    std::fs::write(
        ui.join("x.rs"),
        "fn f() {\n    // .radius(1.0)\n    el.radius(7.0)\n}\n",
    )
    .expect("a scratch view");
    let found = problems(&root);
    std::fs::remove_dir_all(&root).expect("removing the scratch tree");
    assert_eq!(
        found,
        ["src/ui/x.rs:3: raw radius `.radius(7.0)` -- use tokens.radius.*"]
    );
}
