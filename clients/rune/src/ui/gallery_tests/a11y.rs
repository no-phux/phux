//! The gallery's surfaces as a screen reader meets them: every page the
//! visual review paints, linted (`test_support::a11y`) with no GPU, with and
//! without a reader.

use super::fixture::{Locale, Look};
use super::{PHONE, Page, settle, window, window_with};
use crate::desk::Desk;

/// The window, then each surface the gallery opens over it.
const PAGES: [Page; 6] = [
    ("window", |_| {}),
    ("palette", Desk::toggle_palette),
    ("settings", |d| d.settings_open = true),
    ("inbox", Desk::toggle_inbox),
    ("machines", Desk::toggle_machines),
    ("raw-relaunch", |d| {
        d.raw_relaunch.document =
            Some("{\"operation\":\"exact\",\"recipe\":{\"argv\":[\"claude\"]}}".into());
    }),
];

fn findings(split: bool, reading: bool) -> Vec<String> {
    let look = Look::HouseDark;
    let mut found = Vec::new();
    for (page, open) in PAGES {
        let mut rt = window_with(PHONE, look.dark(), look.theme(), Locale::En, split);
        rt.update(|d, _| {
            d.set_assistive_reader(reading);
        });
        settle(&mut rt);
        rt.update(|d, _| open(d));
        settle(&mut rt);
        let tree = rt.accessibility_json();

        let controls = crate::test_support::a11y::controls(&tree);
        assert!(controls >= 1, "{page}: only {controls} controls: {tree}");
        found.extend(
            (crate::test_support::a11y::lint(&tree).into_iter())
                .map(|f| format!("{page}/reading={reading}: {f}")),
        );
    }
    found
}

#[test]
fn every_gallery_surface_reads_without_a_finding() {
    let mut found = Vec::new();
    for reading in [false, true] {
        found.extend(findings(false, reading));
        found.extend(findings(true, reading));
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_phone_window_names_its_terminal() {
    let mut rt = window(PHONE, true, None, Locale::En);
    settle(&mut rt);
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("\"role\":\"terminal\""), "{tree}");
}
