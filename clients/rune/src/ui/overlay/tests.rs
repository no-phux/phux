//! The overlays and modal surfaces on tokens (Lane C): painted
//! through Rune's real renderer over a populated window, walked from the
//! keyboard; their motion is the gate's (`motion_gate/overlays.rs`). Each
//! frame is `gallery/overlay-NAME` (`test_support::snap`).

use crate::num;
use rune::{Env, Key, KeyEvent, Mods, PointerPress, Runtime};

use crate::desk::{Desk, NoticeKind};
use crate::test_support::drive::settle;
use crate::test_support::server::{self, agent, pane, session};
use crate::theme::Theme;

use crate::test_support::SCALE;
mod find;
mod glance;
mod help;
mod motion;
mod rail;
mod stack;
mod updates;
use crate::test_support::GALLERY;

const SCREEN: &str = "\x1b[2J\x1b[H\x1b[1;38;5;208m✻\x1b[0m Welcome to \x1b[1mClaude Code\x1b[0m\r\n\r\n\
\x1b[2m> \x1b[0mrestyle the overlays on tokens\r\n\r\n\
\x1b[38;5;245m⏺\x1b[0m Reading \x1b[1mclients/rune/src/ui/overlay.rs\x1b[0m\r\n\
   Compiling phux-rune v0.1.0\r\n\
    Finished `test` profile [unoptimized + debuginfo] target(s) in 41.2s\r\n\
test result: \x1b[32mok\x1b[0m. 1412 passed; 0 failed; 3 ignored\r\n";

/// A window attached to a populated server, the first terminal on screen
/// with output, agents waiting (`waiting`) or none.
fn window(dark: bool, theme: Option<&'static Theme>, waiting: bool) -> Runtime<Desk> {
    let mut replica = crate::test_support::terminal::Replica::new(120, 40, 1);
    replica.feed(SCREEN);
    let mut desk = crate::test_support::window();
    desk.settings.theme = theme;
    replica.show(&mut desk);
    let (phux, site) = (session(1, "phux", 1), session(2, "website", 2));
    let panes = vec![
        pane(1, &phux, "restyle overlays", None),
        pane(2, &phux, "cargo test", None),
        pane(3, &phux, "review #2617", None),
        pane(4, &site, "docs build", None),
    ];
    let topology = crate::desk::topology(vec![phux, site], panes);
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, GALLERY, Env::new(dark, SCALE));
    rt.on_key = Some(Desk::key);
    rt.frame(0.0);
    rt.update(move |d, _| {
        d.connection.topology = Some(topology);
        if waiting {
            for event in [
                agent(1, "claude", "working"),
                agent(3, "codex", "blocked"),
                agent(4, "claude", "done"),
            ] {
                d.activities.apply(&event, &[]);
            }
        }
    });
    rt
}

/// The frame as the app shows it, blended in sRGB; written out as a
/// `gallery` frame. The pixels come back for the checks.
fn paint(gpu: &rune::render::Gpu, rt: &mut Runtime<Desk>, name: &str) -> Vec<u8> {
    let file = format!("overlay-{name}");
    server::paint(gpu, rt, GALLERY, SCALE, "gallery", &file)
}

/// The pixel at window point `(x, y)`.
fn at(pixels: &[u8], x: f32, y: f32) -> [u8; 4] {
    let w = num::sat_usize(GALLERY.0 * SCALE);
    let (px, py) = (num::sat_usize(x * SCALE), num::sat_usize(y * SCALE));
    let i = (py * w + px) * 4;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn distance(a: [u8; 4], b: [u8; 4]) -> u32 {
    (0..3).map(|i| u32::from(a[i].abs_diff(b[i]))).sum()
}

fn press(rt: &mut Runtime<Desk>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

fn focused(rt: &Runtime<Desk>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .and_then(|e| e.key)
}

/// The node in an accessibility dump whose `field` is `want`.
fn find_by<'a>(
    node: &'a rune::rune_json::Value,
    field: &str,
    want: &str,
) -> &'a rune::rune_json::Value {
    fn walk<'a>(
        node: &'a rune::rune_json::Value,
        field: &str,
        want: &str,
    ) -> Option<&'a rune::rune_json::Value> {
        if node[field] == want {
            return Some(node);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|child| walk(child, field, want))
    }
    walk(node, field, want).unwrap_or_else(|| panic!("no {field} {want} in the tree"))
}

fn has(node: &rune::rune_json::Value, state: &str) -> bool {
    node["states"]
        .as_array()
        .is_some_and(|states| states.iter().any(|s| s == state))
}

fn open_menu(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| {
        d.pointer.menu = Some(PointerPress { x: 420.0, y: 260.0 });
    });
}

/// The looks the overlays are checked in: the house look both ways, a
/// light theme derived by the solver, and the house light under increased
/// contrast.
const LOOKS: [(&str, bool, Option<&str>, bool); 4] = [
    ("dark", true, None, false),
    ("light", false, None, false),
    ("solarized-light", false, Some("solarized-light"), false),
    ("light-contrast-more", false, None, true),
];

/// One surface opened over a fresh window. Each frame paints from its own
/// runtime: an offscreen renderer per paint starts with an empty glyph
/// atlas, which a runtime that already shaped its text would not refill.
type Open = fn(&mut Desk);

fn palette_query(d: &mut Desk, query: &str) {
    d.toggle_palette();
    d.palette_query.replace_text(query);
    d.palette_edited();
}

fn find_text(d: &mut Desk, query: &str) {
    d.open_find();
    d.connection.find_query.replace_text(query);
    d.run_search();
}

const SURFACES: [(&str, Open); 13] = [
    ("palette", Desk::toggle_palette),
    ("palette-sessions", |d| {
        d.toggle_palette();
        d.palette_mode = crate::palette::Mode::Sessions;
    }),
    ("palette-no-match", |d| palette_query(d, "htop -d 5")),
    ("palette-resize", |d| palette_query(d, "resize")),
    ("palette-matches", |d| palette_query(d, "re")),
    ("context-menu", |d| {
        d.pointer.menu = Some(PointerPress { x: 420.0, y: 260.0 });
    }),
    ("find", |d| find_text(d, "cargo")),
    ("find-long", |d| {
        let long = "thread 'main' panicked at src/ui/overlay.rs: called unwrap on None";
        find_text(d, long);
    }),
    ("find-miss", |d| find_text(d, "no such words")),
    ("toast", |d| {
        d.offer("A new phux is ready to install.", "Show me", |_| {});
    }),
    ("toast-error", |d| {
        d.say(
            NoticeKind::Error,
            "Couldn't reach the host: connection refused.",
        );
    }),
    ("inbox", Desk::toggle_inbox),
    ("news", Desk::toggle_news),
];

#[test]
fn ui_cycle_overlays() {
    let mut rt = window(true, None, true);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let _catalog = crate::test_support::ui_cycle::hold_plugin_catalog(&mut rt.state);
    rt.update(|d, _| {
        d.connection.tabs.list = vec![crate::test_support::tab(1, true)];
        d.rename_active_tab();
    });
    crate::test_support::drive::settle_animations(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("rename-field"));
    press(&mut rt, Key::Escape);
    assert!(rt.find("rename-field").is_none());
    assert!(rt.state.modal().is_none());
    assert_eq!(SURFACES.len(), 13);
    for (name, open) in SURFACES {
        rt.update(|d, tx| {
            d.close_palette();
            d.pointer.menu = None;
            d.close_find();
            d.dismiss_notice();
            d.close_inbox();
            // The gallery's "cargo" is a pane title, not terminal output.
            if name == "find" {
                find_text(d, "Compiling");
            } else {
                open(d);
            }
            tx.instant();
        });
        crate::test_support::drive::settle_ticks(&mut rt);
        let key = match name {
            "palette-no-match" => {
                crate::test_support::ui_cycle::creation_rows(rt.elements(), "htop -d 5");
                "palette-results"
            }
            "palette-sessions" => "palette-mode",
            "palette-matches" | "palette-resize" => "palette-results",
            "find" | "find-long" | "find-miss" => {
                let tree = rt.accessibility_json();
                assert_eq!(
                    has(find_by(&tree, "key", "find-query"), "invalid"),
                    name != "find",
                    "{name}"
                );
                "find-bar"
            }
            "toast" => {
                assert!(rt.find("toast-offer").is_none(), "click for actions");
                "toast"
            }
            "toast-error" => {
                assert_eq!(rt.state.toasts().entries().len(), 1);
                assert!(rt.find("toast-offer").is_none());
                assert_alert(&rt, "Couldn't reach the host: connection refused.");
                "toast"
            }
            _ => name,
        };
        assert!(rt.find(key).is_some(), "{name}: {key}");
    }
    let mut rt = window(true, None, false);
    rt.update(|d, _| d.toggle_inbox());
    settle(&mut rt);
    assert!(rt.find("inbox-empty").is_some());
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    crate::desk::surfaces::feature_over_popup();
}

/// The overlay gallery paints.
#[test]
fn overlay_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for (tag, dark, theme, more) in LOOKS {
        for (name, open) in SURFACES {
            let mut rt = window(dark, theme.and_then(crate::theme::find), true);
            rt.set_system_increased_contrast(more);
            settle(&mut rt);
            rt.update(move |d, _| open(d));
            paint(gpu, &mut rt, &format!("{name}-{tag}"));
        }
    }
    for (tag, dark) in [("dark", true), ("light", false)] {
        let mut rt = window(dark, None, false);
        settle(&mut rt);
        rt.update(|d, _| d.toggle_inbox());
        paint(gpu, &mut rt, &format!("inbox-empty-{tag}"));
    }
}

/// The palette's edge reads in light mode: `border.base` where the panel
/// meets the scrim, not the old white hairline that vanished there.
#[test]
fn light_palette_border_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    let mut rt = window(false, None, true);
    rt.update(|d, _| d.toggle_palette());
    let pixels = paint(gpu, &mut rt, "palette-border-light");
    let panel = crate::ui::element(&rt, "palette");
    let [x, y, w, h] = panel.rect;
    let mid = y + h / 2.0;
    let half = 0.5 / SCALE;
    let edge = at(&pixels, x + half, mid);
    let inside = at(&pixels, x + 6.0, mid);
    let outside = at(&pixels, x - 6.0, mid);
    assert!(
        distance(edge, inside) >= 12 && distance(edge, outside) >= 12,
        "edge {edge:?} against inside {inside:?} and outside {outside:?} ({w} wide)"
    );
}

/// Settings rim remains visible over its detail background.
#[test]
fn settings_rim_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for dark in [true, false] {
        let mut rt = window(dark, None, true);
        rt.set_system_contrast(Some(crate::test_support::visual::forced_colors(dark)));
        rt.update(|d, _| d.settings_open = true);
        let theme = if dark { "dark" } else { "light" };
        let pixels = paint(gpu, &mut rt, &format!("settings-forced-rim-{theme}"));
        let [x, y, w, h] = crate::ui::element(&rt, "settings").rect;
        let mid = y + h / 2.0;
        let edge = at(&pixels, x + w - 0.5 / SCALE, mid);
        let inside = at(&pixels, x + w - 6.0, mid);
        assert!(
            distance(edge, inside) > 384,
            "dark={dark}: {edge:?} {inside:?}"
        );
    }
}

/// The forced colour palette marks the keyboard pick while the query keeps focus.
#[test]
fn forced_palette_pick_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for dark in [true, false] {
        let mut rt = window(dark, None, true);
        rt.set_system_contrast(Some(crate::test_support::visual::forced_colors(dark)));
        rt.update(|d, _| d.toggle_palette());
        settle(&mut rt);
        press(&mut rt, Key::Down);
        let pixels = paint(
            gpu,
            &mut rt,
            if dark {
                "palette-forced-dark"
            } else {
                "palette-forced-light"
            },
        );
        let picked = crate::ui::element(&rt, "palette-row-1");
        let previous = crate::ui::element(&rt, "palette-row-0");
        assert!(picked.item_selected && !previous.item_selected);
        assert!(crate::ui::element(&rt, "palette-query").focused);
        let leading = |rect: [f32; 4]| {
            let [x, y, _, h] = rect;
            at(&pixels, x + 1.0, y + h / 2.0)
        };
        assert_ne!(leading(picked.rect), leading(previous.rect));
    }
}

/// The kit menu walked from the keyboard: it opens on its first item,
/// the arrows move through the items, Escape closes it and gives the
/// keyboard back to what had it.
#[test]
fn the_context_menu_walks_from_the_keyboard_and_escape_returns_focus() {
    let mut rt = window(true, None, false);
    settle(&mut rt);
    let before = focused(&rt);
    open_menu(&mut rt);
    settle(&mut rt);
    let menu = crate::ui::element(&rt, "context-menu");
    assert_eq!(menu.role, "menu");
    let items: Vec<_> = (rt.elements().into_iter())
        .filter(|e| e.role == "menuitem")
        .collect();
    assert_eq!(
        items.len(),
        crate::desk::CONTEXT_MENU.len(),
        "one item per action"
    );
    assert!(
        items
            .iter()
            .any(|e| e.label.as_deref() == Some("Copy Selection")),
        "items say their actions"
    );
    let opened = focused(&rt);
    assert!(
        opened
            .as_deref()
            .is_some_and(|k| k.starts_with("context-item")),
        "the menu takes the keyboard: {opened:?}"
    );
    // A pointer opened it: the first arrow shows the keyboard's place.
    press(&mut rt, Key::Down);
    let first = focused(&rt);
    assert!(
        first
            .as_deref()
            .is_some_and(|k| k.starts_with("context-item"))
    );
    press(&mut rt, Key::Down);
    let next = focused(&rt);
    assert!(
        next.as_deref()
            .is_some_and(|k| k.starts_with("context-item"))
            && next != first,
        "Down moves to the next item: {first:?} then {next:?}"
    );
    press(&mut rt, Key::Up);
    assert_eq!(focused(&rt), first, "Up comes back");
    press(&mut rt, Key::Escape);
    assert!(rt.state.pointer.menu.is_none(), "Escape closes it");
    assert!(
        rt.state.modal().is_none(),
        "the terminal has the keys again"
    );
    for _ in 0..60 {
        rt.frame(4.0);
    }
    assert!(rt.find("context-menu").is_none());
    assert_eq!(focused(&rt), before, "focus goes back where it was");
}

/// Every context row shows its whole title: the kit's fixed minimum width
/// once cut "Screenshot to Terminal" to "Screenshot to…".
#[test]
fn the_context_menu_is_wide_enough_for_every_title() {
    let mut rt = window(true, None, false);
    settle(&mut rt);
    open_menu(&mut rt);
    settle(&mut rt);
    let style = crate::ui::tokens_for(true, None).kit.ty.ui_compact;
    let labels: Vec<_> = (rt.elements().into_iter())
        .filter(|e| e.key.as_deref() == Some("label") && e.path.contains("context-item"))
        .collect();
    assert_eq!(labels.len(), crate::desk::CONTEXT_MENU.len());
    for label in labels {
        let words = label.text.clone().unwrap_or_default();
        let (need, _) = rune::text::measure(&words, &[], style, None);
        assert!(
            label.rect[2] + 0.5 >= need,
            "{words:?} is cut: {} of {need}",
            label.rect[2]
        );
    }
}

/// A menu row runs its action and closes the menu; the tab menu disables
/// Close Tab while the tab is locked.
#[test]
fn a_menu_pick_runs_its_action_and_a_locked_tab_cannot_close() {
    let mut rt = window(true, None, false);
    open_menu(&mut rt);
    settle(&mut rt);
    let find = (rt.elements().into_iter())
        .find(|e| e.role == "menuitem" && e.label.as_deref() == Some("Find in Terminal"))
        .and_then(|e| e.key)
        .expect("a Find row");
    let (x, y) = rt.find(&find).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert!(rt.state.pointer.menu.is_none());
    assert!(rt.state.connection.find.is_some(), "Find ran");

    rt.update(|d, _| {
        d.connection.tabs.list = vec![crate::desk::Tab {
            id: [7; 16],
            name: "work".into(),
            resources: Vec::new(),
            active: true,
            stacked: Vec::new(),
            locked: true,
        }];
        d.pointer.menu_for = crate::desk::MenuFor::Tab([7; 16]);
        d.pointer.menu = Some(PointerPress { x: 420.0, y: 260.0 });
    });
    settle(&mut rt);
    let tree = rt.accessibility_json();
    let close = find_by(&tree, "name", "Close Tab");
    assert!(
        has(close, "disabled"),
        "a locked tab refuses to close: {close}"
    );
    let lock = (rt.elements().into_iter())
        .find(|e| e.role == "menuitem" && e.label.as_deref() == Some("Unlock Tab"));
    assert!(lock.is_some(), "the lock row says which way it goes");
}

fn assert_alert(rt: &Runtime<Desk>, text: &str) {
    let alerts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "alert")
        .map(|e| e.text.expect("alert text"))
        .collect();
    assert_eq!(alerts, [text]);
    // Check the exported native tree too: a parent button label containing
    // the message can deduplicate away its live alert in Rune's a11y walk.
    let tree = rt.accessibility_json();
    let alert = find_by(&tree, "role", "alert");
    assert_eq!(alert["name"], text);
    assert!(has(alert, "live-assertive"), "errors announce immediately");
}

/// The toast is a notifications region with a named way to dismiss it,
/// and an error carries the failed mark beside its words.
#[test]
fn the_toast_is_a_region_and_an_error_carries_its_mark() {
    let mut rt = window(true, None, false);
    rt.update(|d, _| d.say(NoticeKind::Error, "Couldn't reach the host."));
    settle(&mut rt);
    let region = crate::ui::element(&rt, "toast-region");
    assert_eq!(region.role, "region");
    assert_eq!(region.label.as_deref(), Some("Notifications"));
    let close = crate::ui::element(&rt, "toast-close");
    assert_eq!(close.label.as_deref(), Some("Dismiss"));
    assert_alert(&rt, "Couldn't reach the host.");
    let words = crate::ui::element(&rt, "toast");
    let toast = rt.presented("toast").unwrap().0;
    assert!(toast[2] > 0.0 && words.rect[3] > 0.0);
}

#[test]
fn phone_toast_actions_are_separate_full_touch_targets() {
    let mut rt = window(true, None, false);
    rt.set_viewport((320.0, 568.0), 2.0);
    rt.update(|d, _| {
        d.phone = Some(crate::desk::phone::Phone::default());
        d.set_accessibility(false, "UICTContentSizeCategoryAccessibilityXXXL");
        d.offer("A new phux is ready to install.", "Show me", |_| {});
    });
    settle(&mut rt);
    let offer = crate::ui::element(&rt, "toast-offer").visible;
    let dismiss = crate::ui::element(&rt, "toast-close").visible;
    for [_, _, width, height] in [offer, dismiss] {
        assert!(width >= 44.0 && height >= 44.0);
    }
    // Phone notices place the offer below the message and its close button.
    assert!(dismiss[1] + dismiss[3] <= offer[1]);
    for [x, _, width, _] in [offer, dismiss] {
        assert!(x >= 0.0 && x + width <= rt.viewport().0);
    }
}
