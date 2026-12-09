//! The palette and the session switcher are glances: the window stays in
//! sight under them, the switcher leads with where you just were and says
//! what each session is up to, and a search that finds nothing offers
//! what to do with the query.

use super::*;
use crate::palette::{Mode, Target};

/// The window `window` builds with `open` run over it, settled.
fn opened(open: impl FnOnce(&mut Desk) + 'static) -> Runtime<Desk> {
    let mut rt = window(true, None, true);
    settle(&mut rt);
    rt.update(move |d, _| open(d));
    settle(&mut rt);
    rt
}

/// The terminal under the palette keeps most of its contrast: the scrim a
/// blocking sheet takes is a third as dark under a picker.
#[test]
fn the_palette_dims_the_window_only_lightly() {
    let gpu = crate::test_support::gpu();
    let mut rt = window(true, None, true);
    settle(&mut rt);
    let bare = paint(gpu, &mut rt, "glance-bare");
    rt.update(|d, _| d.toggle_palette());
    settle(&mut rt);
    let under = paint(gpu, &mut rt, "glance-palette");
    // The welcome line's text, left of the panel.
    let text = crate::ui::element(&rt, "palette").rect;
    let (x, y) = (text[0] - 40.0, 108.0 / 2.0);
    let ground = (text[0] - 40.0, text[1] + text[3] + 120.0);
    let contrast = |p: &[u8]| distance(at(p, x, y), at(p, ground.0, ground.1));
    let (before, after) = (contrast(&bare), contrast(&under));
    assert!(
        after * 10 >= before * 7,
        "the text keeps at least 70% of its contrast: {before} -> {after}"
    );
    assert!(rt.find("palette-wash").is_some());
}

/// The switcher lists the session you were last in first, so Return goes
/// back to it, and the one you are in last; each says what its terminals
/// ask, as the sidebar does, with its agents' tiles.
#[test]
fn the_switcher_leads_with_the_last_session_and_says_its_state() {
    let rt = opened(|d| {
        crate::palette::sections::visited("website");
        d.toggle_palette();
        d.palette_mode = Mode::Sessions;
    });
    let hits = rt.state.palette_hits();
    let names: Vec<_> = hits.iter().map(|h| h.item.target.clone()).collect();
    assert_eq!(
        names,
        [
            Target::Session("website".to_owned()),
            Target::Session("phux".to_owned())
        ]
    );
    let label = |key: &str| crate::ui::element(&rt, key).label.unwrap_or_default();
    assert_eq!(label("palette-row-0"), "website, done");
    assert_eq!(label("palette-row-1"), "phux, needs you");
    // The word stands where the pane count was.
    let texts: Vec<String> = (rt.elements().into_iter()).filter_map(|e| e.text).collect();
    let counts = ["1 pane", "3 panes"];
    assert!(
        !texts.iter().any(|t| counts.contains(&t.as_str())),
        "{texts:?}"
    );
    for key in ["palette-agents-0", "palette-agents-1"] {
        assert!(rt.find(key).is_some(), "{key}");
    }
}

/// A query nothing matches offers it as a new session's name, then as a
/// command line to run; Return takes the first. No count claims results.
#[test]
fn a_search_that_finds_nothing_offers_what_to_do_with_it() {
    let rt = opened(|d| {
        d.toggle_palette();
        d.palette_query.replace_text("htop -d 5");
        d.palette_edited();
    });
    let targets: Vec<_> = (rt.state.palette_hits().into_iter())
        .map(|h| h.item.target)
        .collect();
    assert_eq!(
        targets,
        [
            Target::NewSession("htop -d 5".to_owned()),
            Target::RunInTab("htop -d 5".to_owned())
        ]
    );
    assert_eq!(rt.state.palette_picked, 0);
    assert!(rt.find("palette-no-results").is_none());
    assert!(rt.find("palette-count").is_none(), "no results are counted");
    assert!(
        rt.find("palette-section-0").is_none(),
        "one list, no headings"
    );
}
