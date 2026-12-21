//! The maintained matrix: sizes, geometry and the exporter each case names.

use std::path::Path;

use serde_json::json;

use super::inventory::{self, FAMILIES, Geometry, Inventory, exporter_for, g};
use super::motion::stage_of;
use super::navigation::zoomed;
use super::package::validate_required_geometry;
use super::tests::{FAMILY_COUNTS, stem};

#[test]
fn each_matrix_keeps_its_size_and_exporter() {
    let mut all = inventory::required();
    let counts = FAMILIES.map(|family| {
        let prefix = format!("{family}/");
        all.keys().filter(|path| path.starts_with(&prefix)).count()
    });
    assert_eq!(counts, FAMILY_COUNTS);
    assert_eq!(all.len(), FAMILY_COUNTS.iter().sum::<usize>());
    for (path, &geometry) in &all {
        for value in <[_; 3]>::from(geometry) {
            assert!(value.is_finite() && value > 0.0, "{path}: {value}");
        }
    }
    check_session_browser(&mut all);
    check_sidebar_hierarchy(&all);
    let matrices: [(&str, usize, &str); 21] = [
        ("navigation/native-keyboard-", 64, "phone_native_keyboard"),
        ("navigation/titles-", 72, "phone_resource_titles"),
        ("navigation/actions-", 216, "phone_actions"),
        ("navigation/terminal-find-", 160, "terminal_find"),
        ("navigation/menu-", 12, "phone_session_menu"),
        ("navigation/composer-", 112, "phone_composer"),
        ("navigation/reconnect-", 224, "reconnect_feedback"),
        ("navigation/pane-picker-", 48, "phone_pane_picker"),
        ("navigation/session-search-", 144, "phone_session_search"),
        ("navigation/batched-swipe-", 80, "batched_swipe"),
        ("navigation/dismiss-", 560, "dismiss_motion"),
        ("navigation/motion-", 408, "page_motion"),
        ("navigation/switcher-swipe-", 24, "switcher_swipe"),
        ("inbox/acp-form-", 152, "acp_form"),
        ("inbox/acp-ask-owner-", 60, "acp_ask_owner"),
        ("inbox/phone-acp-", 24, "phone_acp"),
        ("settings/machine-setup-", 36, "machine_setup"),
        ("settings/machine-colour-", 76, "machine_colour"),
        ("settings/machine-picker-host-", 48, "machine_picker_host"),
        ("settings/machine-checklist-", 144, "machine_checklist"),
        ("settings/machine-retry-", 112, "machine_retry"),
    ];
    for (prefix, count, exporter) in matrices {
        assert_matrix(&all, prefix, count, exporter);
    }
}

// Remove the browser frames after checking them: actions-dark and actions-light
// share the phone actions prefix but belong to a different exporter.
fn check_session_browser(all: &mut Inventory) {
    for (w, h) in [(320, 568), (393, 852)] {
        let path = format!("navigation/crowded-sessions-{w}.png");
        assert_eq!(all.get(&path), Some(&g(w, h, 1)), "{path}");
        assert_eq!(
            case_exporter(&path),
            "crowded_sessions_visual_review_frames"
        );
    }
    for (w, h) in [(320, 568), (393, 852), (768, 1024)] {
        for theme in ["dark", "light"] {
            for state in [
                "inventory",
                "folded",
                "scrolled",
                "matching",
                "search",
                "actions",
                "loading",
            ] {
                let path = format!("navigation/{state}-{theme}-{w}.png");
                assert_eq!(all.remove(&path), Some(g(w, h, 1)), "{path}");
                assert_eq!(case_exporter(&path), "session_browser_visual_review_frames");
            }
        }
    }
}

fn check_sidebar_hierarchy(all: &Inventory) {
    let mut regular = 0;
    let mut long = 0;
    for path in all
        .keys()
        .filter(|p| p.starts_with("navigation/sidebar-hierarchy-"))
    {
        let expected = if path.contains("-single-long-") {
            long += 1;
            "sidebar_hierarchy_visual_review_frames_with_long_single_rows"
        } else {
            regular += 1;
            "sidebar_hierarchy_visual_review_frames"
        };
        assert_eq!(case_exporter(path), expected, "{path}");
    }
    assert_eq!((regular, long), (72, 36));
}

#[test]
fn narrower_desktop_cases_extend_rather_than_replace_the_maintained_sizes() {
    let cases = inventory::required();
    for width in [640, 520] {
        for theme in ["dark", "light"] {
            let name = format!("inbox/desktop-question-{theme}-{width}x360-1x.png");
            assert_eq!(cases[&name], g(width, 360, 1));
        }
    }
    for (form, width) in [("desktop-min", 640), ("desktop-narrow", 520)] {
        for suffix in ["", "-terminal", "-about-revealed"] {
            let name = format!("settings/{form}{suffix}.png");
            assert_eq!(cases[&name], g(width, 360, 1));
        }
        for theme in ["dark", "light"] {
            let name = format!("settings/machine-colour-{form}-ordinary-{theme}-1x.png");
            assert_eq!(cases[&name], g(width, 360, 1));
        }
    }
}

fn case_exporter(path: &str) -> &'static str {
    let (family, _) = path.split_once('/').unwrap();
    exporter_for(family, stem(path))
}

fn assert_matrix(all: &Inventory, prefix: &str, count: usize, exporter: &str) {
    let exporter = format!("{exporter}_visual_review_frames");
    let mut found = 0;
    for path in all.keys().filter(|path| path.starts_with(prefix)) {
        assert_eq!(case_exporter(path), exporter, "{path}");
        found += 1;
    }
    assert_eq!(found, count, "{prefix}");
}

#[test]
fn opencode_launch_matrix_keeps_its_size_and_exporter() {
    let all = inventory::required();
    assert_matrix(&all, "navigation/opencode-launch-", 10, "opencode_launch");
    assert_eq!(
        exporter_for("navigation", "opencode-launch-phone-sessions-keyboard"),
        "opencode_launch_visual_review_frames"
    );
}

#[test]
fn every_exporter_is_a_real_review_test() {
    fn sources(dir: &Path, text: &mut String) {
        for path in std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
        {
            if path.is_dir() {
                sources(&path, text);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                text.push_str(&std::fs::read_to_string(path).unwrap());
            }
        }
    }
    let mut text = String::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut text,
    );
    let exporters: std::collections::BTreeSet<_> = inventory::required()
        .keys()
        .map(|path| case_exporter(path))
        .collect();
    for exporter in exporters {
        assert!(
            text.contains(&format!("fn {exporter}()")),
            "no review test named {exporter}"
        );
    }
}

#[test]
fn stems_dispatch_to_their_exporters() {
    for (path, exporter) in [
        ("inbox/phone-acp-input-dark-320x280-1x", "phone_acp"),
        ("settings/phone-appearance-before", "settings_appearance"),
        ("settings/desktop", "settings_native"),
        (
            "settings/size-small-dark-ax5-text-bigger-1x",
            "settings_size",
        ),
        (
            "settings/theme-native-small-light-ax5-revealed-2x",
            "settings_theme",
        ),
        (
            "settings/machine-colour-small-large-keyboard-light-2x-focused",
            "machine_colour",
        ),
        (
            "settings/machine-checklist-native-small-dark-ax5-action-revealed-2x",
            "machine_checklist",
        ),
        ("navigation/retina-2x-native-false-640", "retina_navigation"),
        (
            "navigation/sidebar-focus-dark-normal-row-1100x720-2x",
            "sidebar_focus",
        ),
        (
            "navigation/header-split-dark-native-true-2x-640",
            "phone_header",
        ),
        (
            "navigation/states-slow-dark-native-true-2x-786",
            "phone_states",
        ),
        (
            "navigation/pane-motion-horizontal-dark",
            "phone_pane_motion",
        ),
        (
            "navigation/connections-large-light-2x-native-true-bottom-640",
            "phone_connections",
        ),
        (
            "navigation/connections-keyboard-dark-bottom-640",
            "phone_connections_keyboard",
        ),
        ("navigation/canvas-empty-dark-640", "phone_session_canvas"),
        ("navigation/actions-dark-320", "session_browser"),
        ("navigation/inventory-light-393", "session_browser"),
        (
            "navigation/sidebar-hierarchy-owner-setup-light-normal-1100x720-2x",
            "sidebar_hierarchy_owner_setup",
        ),
        ("resources/mixed", "native_resources"),
        ("terminal/underlines-nord-2x", "terminal_rendering"),
    ] {
        let (family, stem) = path.split_once('/').unwrap();
        assert_eq!(
            exporter_for(family, stem),
            format!("{exporter}_visual_review_frames"),
            "{path}"
        );
    }
}

#[test]
fn zoomed_and_keyboard_cases_keep_their_geometry() {
    let all = inventory::required();
    let at = |path: &str| -> Geometry { all[&format!("{path}.png")] };
    let prefixed = |prefix: &'static str| all.iter().filter(move |(p, _)| p.starts_with(prefix));
    // Interface zoom moves logical size and scale, never physical pixels.
    for (path, &(w, h, s)) in prefixed("navigation/sidebar-hierarchy-") {
        let physical = if path.contains("-1100x720-") {
            (2200.0, 1440.0)
        } else {
            (1280.0, 720.0)
        };
        assert_eq!(((w * s).round(), (h * s).round()), physical, "{path}");
        if path.contains("-large-") {
            assert!(
                (s - 2.8).abs() < 1e-6 && (w - physical.0 / 2.8).abs() < 1e-3,
                "{path}"
            );
        }
    }
    for (path, geometry) in prefixed("navigation/reconnect-") {
        if path.contains("-native-true-") {
            assert!(
                [g(320, 340, 2), g(393, 480, 2)].contains(geometry),
                "{path}"
            );
        } else if path.contains("-phone-false-") {
            let large = path.contains("-large-true-");
            assert!(
                (geometry.2 - if large { 1.4 } else { 1.0 }).abs() < 1e-6,
                "{path}"
            );
        }
    }
    let wrong = json!({"png": "navigation/reconnect", "logical": [640, 360], "scale": 1});
    let error = validate_required_geometry(&wrong, Some(zoomed(640, 360, 1))).unwrap_err();
    assert!(error.contains("geometry differs"), "{error}");
    let find =
        "navigation/terminal-find-empty-dark-large-true-phone-false-native-false-640x360-2x-1280";
    assert_eq!(at(find), zoomed(640, 360, 2));
    assert_eq!(at("navigation/canvas-query-top-dark-640"), g(320, 340, 2));
    assert_eq!(at("navigation/canvas-connections-dark-640"), g(320, 478, 2));
    let native = "inbox/acp-form-native-small-long-ax5-dark-";
    assert_eq!(at(&format!("{native}top-320x478-2x")), g(320, 478, 2));
    assert_eq!(
        at(&format!("{native}field-heading-320x340-2x")),
        g(320, 340, 2)
    );
    let retry = "settings/machine-retry-320x340-native-true-dark-large-true-remote-";
    assert_eq!(at(&format!("{retry}true-2x-remove")), g(320, 340, 2));
    assert!(!all.contains_key(&format!("{retry}false-2x-remove.png")));
}

#[test]
fn a_stage_that_ends_like_another_resolves_to_its_own() {
    let dismiss = "dismiss-sessions-left-dark-393x852-2x-reduced-false-short-release";
    assert_eq!(stage_of(dismiss), Some(("short-release", 2)));
    let swipe = "switcher-swipe-dark-393x852-2x-reduced-false-release";
    assert_eq!(stage_of(swipe), Some(("release", 3)));
}
