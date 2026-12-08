//! The gallery's surfaces as a screen reader meets them: every page the
//! visual review paints, linted (`test_support::a11y`) with no GPU, with and
//! without a reader, on the desktop and the phone.

use super::fixture::{Locale, Look};
use super::{GALLERY, PHONE, Page, settle, window_on, window_with};
use crate::desk::Desk;

/// The window, then each surface the gallery opens over it.
const PAGES: [Page; 7] = [
    ("window", |_| {}),
    ("palette", Desk::toggle_palette),
    ("settings", |d| d.settings_open = true),
    ("inbox", Desk::toggle_inbox),
    ("machines", Desk::toggle_machines),
    ("news", Desk::toggle_news),
    ("raw-relaunch", |d| {
        d.raw_relaunch.document =
            Some("{\"operation\":\"exact\",\"recipe\":{\"argv\":[\"claude\"]}}".into());
    }),
];

fn findings(phone: bool, split: bool, reading: bool) -> Vec<String> {
    let size = if phone { PHONE } else { GALLERY };
    let pages = if phone { &PAGES[..1] } else { &PAGES[..] };
    let look = Look::HouseDark;
    let mut found = Vec::new();
    for (page, open) in pages {
        let mut rt = window_with(size, look.dark(), look.theme(), Locale::En, phone, split);
        rt.update(|d, _| {
            d.set_assistive_reader(reading);
        });
        settle(&mut rt);
        rt.update(|d, _| open(d));
        settle(&mut rt);
        let tree = rt.accessibility_json();
        let form = if phone { "phone" } else { "desktop" };
        let controls = crate::test_support::a11y::controls(&tree);
        assert!(
            controls >= 1,
            "{form}/{page}: only {controls} controls: {tree}"
        );
        found.extend(
            (crate::test_support::a11y::lint(&tree).into_iter())
                .map(|f| format!("{form}/{page}/reading={reading}: {f}")),
        );
    }
    found
}

#[test]
fn every_gallery_surface_reads_without_a_finding() {
    let mut found = Vec::new();
    for reading in [false, true] {
        found.extend(findings(false, false, reading));
        found.extend(findings(false, true, reading));
        found.extend(findings(true, false, reading));
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// The phone's window alone, so the import of `window_on` is used.
#[test]
fn the_phone_window_names_its_terminal() {
    let mut rt = window_on(PHONE, true, None, Locale::En, true);
    settle(&mut rt);
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("\"role\":\"terminal\""), "{tree}");
}
