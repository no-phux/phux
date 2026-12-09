//! Every full phone page wears one header: its close stands exactly where
//! the terminal's ⋯ stood, so the control that opened a page closes it.
use super::*;
use crate::ui::element;

/// The pages that share the header, how each opens, and its close.
const PAGES: [(&str, &str); 4] = [
    ("sessions", "phone-navigation-close"),
    ("actions", "phone-navigation-close"),
    ("inbox", "inbox-close"),
    ("settings", "settings-close"),
];

fn open(d: &mut Desk, page: &str) {
    match page {
        "sessions" => d.open_phone_sessions(),
        "actions" => d.open_phone_actions(),
        "inbox" => d.toggle_inbox(),
        _ => d.settings_open = true,
    }
}

fn close_all(rt: &mut Runtime<Desk>) {
    rt.update(|d, tx| {
        d.close_phone_navigation();
        d.close_inbox();
        d.close_settings();
        tx.instant();
    });
    settle_for_snapshot(rt);
}

#[test]
fn every_page_closes_where_more_opened_it() {
    for (size, native) in [((393, 852), false), ((393, 852), true), ((320, 568), true)] {
        for (_, category) in TEXT {
            let (_, mut rt) = detailed_at(size, 1.0);
            rt.set_system_reduced_motion(true);
            rt.update(|d, tx| {
                if native {
                    d.native = Some(crate::mobile::Platform::test());
                }
                d.set_accessibility(false, category);
                tx.instant();
            });
            settle_for_snapshot(&mut rt);
            let more = element(&rt, "phone-more").rect;
            for (page, key) in PAGES {
                rt.update(|d, tx| {
                    open(d, page);
                    tx.instant();
                });
                settle_for_snapshot(&mut rt);
                let close = element(&rt, key).rect;
                assert_eq!(close, more, "{page} at {size:?} {category} native {native}");
                assert!(
                    element(&rt, key)
                        .label
                        .as_deref()
                        .is_some_and(|l| l.starts_with("Close"))
                );
                close_all(&mut rt);
            }
        }
    }
}

#[test]
fn actions_has_one_close_and_sessions_says_close_not_done() {
    let (_, mut rt) = detailed_at((393, 852), 1.0);
    for page in ["sessions", "actions"] {
        rt.update(|d, tx| {
            open(d, page);
            tx.instant();
        });
        settle_for_snapshot(&mut rt);
        assert!(rt.find("phone-navigation-dock-close").is_none());
        assert!(
            !rt.elements()
                .iter()
                .any(|e| matches!(e.text.as_deref(), Some("Done" | "Back to terminal"))),
            "{page}"
        );
        close_all(&mut rt);
    }
}

#[test]
fn settings_search_sits_under_its_header() {
    let (_, mut rt) = detailed_at((393, 852), 1.0);
    rt.update(|d, tx| {
        open(d, "settings");
        tx.instant();
    });
    settle_for_snapshot(&mut rt);
    let close = element(&rt, "settings-close").rect;
    let query = element(&rt, "settings-query").rect;
    assert!(query[1] >= close[1] + close[3], "{query:?} under {close:?}");
    assert!(query[1] < 120.0, "search leads the page: {query:?}");
}
