//! The window chrome's own gallery (lane B): the sidebar with every
//! mark on the ladder, the tab strip, the confirm bar and the split cards,
//! painted through Rune's real renderer in the house look's two modes,
//! under increased contrast and in the +40% pseudo-locale.
//! Each frame is `gallery/chrome-*` (`test_support::snap`).

use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_client_runtime::control::Event;
use phux_protocol::ids::{ResourceId, SessionKey};
use rune::{Env, Runtime};

use crate::desk::{Desk, Pending, Tab};
use crate::test_support::server::{self, agent, pane, session};

mod attention;
mod sidebar_focus;
mod sidebar_hierarchy;
mod workspace;

use crate::test_support::{GALLERY, SCALE};

/// The fixture's sessions, terminals and tabs, in `en-XA` when `long`:
/// accented and padded 40%, so a truncating word shows.
fn named(long: bool) -> (phux_client_runtime::control::Topology, Vec<Tab>) {
    let t = |s: &str| {
        if long {
            crate::ui::gallery_tests::fixture::pseudo(s)
        } else {
            s.to_owned()
        }
    };
    let (work, site) = (session(1, t("phux"), 1), session(2, t("website"), 2));
    let names = [
        "restyle sidebar",
        "review",
        "deploy",
        "cargo test",
        "logs",
        "docs build",
        "notes",
        "shell",
    ];
    let panes: Vec<_> = (1..=8u32)
        .zip(names)
        .map(|(id, name)| {
            let home = if id <= 5 { &work } else { &site };
            pane(id, home, t(name), None)
        })
        .collect();
    let mut topology = crate::desk::topology(vec![work, site], panes);
    server::terminal_resources(&mut topology);
    let tab = |id: u8, name: &str, resources: &[u32], active: bool, locked: bool| Tab {
        id: [id; 16],
        name: t(name),
        resources: resources.iter().copied().map(ResourceId::local).collect(),
        active,
        stacked: Vec::new(),
        locked,
    };
    let tabs = vec![
        tab(1, "build", &[1, 2], true, false),
        tab(2, "review", &[3], false, false),
        tab(3, "deploy", &[4], false, true),
    ];
    (topology, tabs)
}

/// Rename everything in `rt`; the marks stay, keyed by id.
fn rename(rt: &mut Runtime<Desk>, long: bool) {
    let (topology, tabs) = named(long);
    rt.update(move |d, _| {
        d.connection.topology = Some(topology);
        d.connection.tabs.list = tabs;
    });
}

/// Two sessions whose terminals hold every mark the window draws, two
/// panes split side by side (the keyboard's lit), three tabs, and a close
/// waiting on its confirmation. Two shells are still running commands:
/// [`finish`] ends them, once they have run long enough to report.
fn window(dark: bool) -> Runtime<Desk> {
    let mut replica = crate::test_support::terminal::Replica::new(120, 40, 1);
    replica.feed("\x1b[2J\x1b[H$ cargo test --locked\r\n   Compiling phux-rune\r\n");
    let mut desk = crate::test_support::window();
    // The gallery reviews the strip beside the sidebar.
    desk.settings.tab_bar = phux_config_core::rune::TabBar::Top;
    replica.show(&mut desk);
    desk.connection.layout = Some(LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio: 0.55,
        left: Box::new(LayoutNode::Leaf(replica.terminal.clone())),
        right: Box::new(LayoutNode::Leaf(ResourceId::local(9))),
    });
    desk.pending = Some(Pending::Close(ResourceId::local(4)));
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, GALLERY, Env::new(dark, SCALE));
    rt.frame(0.0);
    rename(&mut rt, false);
    rt.update(move |d, _| {
        let started = |id| Event::CommandStarted {
            terminal_id: ResourceId::local(id),
        };
        for event in [
            agent(1, "claude", "working"),
            agent(2, "codex", "blocked"),
            agent(3, "claude", "done"),
            started(4),
            Event::Bell {
                terminal_id: ResourceId::local(5),
            },
            agent(6, "gemini", "idle"),
            started(7),
            started(8),
        ] {
            d.activities.apply(&event, &[]);
        }
    });
    rt
}

/// End the long commands: one failed, one succeeded, each off screen.
fn finish(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| {
        for (id, code) in [(4, 1), (7, 0)] {
            let event = Event::CommandFinished {
                terminal_id: ResourceId::local(id),
                exit_code: Some(code),
            };
            d.activities.apply(&event, &[]);
        }
    });
}

fn paint(gpu: &rune::render::Gpu, rt: &mut Runtime<Desk>, name: &str) {
    server::paint(gpu, rt, GALLERY, SCALE, "gallery", name);
}

/// What every page must show: the ladder's rows, the tabs, the danger
/// confirmation and both cards, each still a Tab stop where it acts.
fn assert_chrome(rt: &Runtime<Desk>, tag: &str) {
    for id in 1..=8 {
        let key = crate::ui::element_keys::sidebar_row(&ResourceId::local(id));
        assert!(
            crate::ui::sidebar::tests::focusable(rt, &key),
            "{tag}: pane row {id} is focusable"
        );
    }
    for i in 0..3 {
        let tab = crate::ui::element(rt, &crate::ui::element_keys::tab(i));
        assert!(tab.focusable, "{tag}: tab {i} is focusable");
        assert_eq!(tab.role, "tab", "{tag}");
    }
    assert!(rt.find("confirm-ok").is_some(), "{tag}: the confirmation");
    let divider = crate::ui::element(rt, "divider-[]");
    assert_eq!(divider.role, "separator", "{tag}");
    assert!(
        divider.focusable,
        "{tag}: the divider steps from the keyboard"
    );
    // Every word on the ladder is on screen beside its mark.
    for word in ["working", "needs you", "done", "failed", "bell", "idle"] {
        let shown = (rt.elements().iter()).any(|e| {
            e.text.as_deref().is_some_and(|t| t.ends_with(word)) || e.label.as_deref() == Some(word)
        });
        assert!(shown, "{tag}: {word}");
    }
}

/// The chrome gallery paints.
#[test]
fn chrome_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    // One fresh window per page: a runtime's glyphs are uploaded to the
    // renderer that first painted them, and each page paints with its own.
    let mut pages = Vec::new();
    for (dark, mode) in [(true, "dark"), (false, "light")] {
        pages.push((window(dark), format!("chrome-{mode}"), false, false));
        let more = format!("chrome-contrast-more-{mode}");
        pages.push((window(dark), more, true, false));
        let long = format!("chrome-en-XA-{mode}");
        pages.push((window(dark), long, false, true));
    }
    // A shell's command reports how it ended only once it ran this long.
    std::thread::sleep(std::time::Duration::from_millis(5_100));
    for (rt, name, more, long) in &mut pages {
        finish(rt);
        rename(rt, *long);
        rt.set_system_increased_contrast(*more);
        paint(gpu, rt, name);
        assert_chrome(rt, name);
    }
}

#[test]
fn confirming_an_end_is_the_danger_button() {
    use super::confirm::destructive;
    let key = SessionKey::new([1; 16]).expect("a key");
    assert!(destructive(&Pending::Close(ResourceId::local(1))));
    assert!(destructive(&Pending::CloseTab(vec![ResourceId::local(1)])));
    assert!(destructive(&Pending::CloseSession(key, "work".to_owned())));
    assert!(!destructive(&Pending::Paste(
        ResourceId::local(1),
        "a\nb".to_owned()
    )));
}

/// The press targets on screen: every button, tab and link that is drawn,
/// shown and inside the window, by key and rect.
fn press_targets(rt: &Runtime<Desk>) -> Vec<(String, [f32; 4])> {
    let (w, h) = GALLERY;
    (rt.elements().iter())
        .filter(|e| matches!(e.role, "button" | "tab" | "link"))
        .filter(|e| !e.inert && !e.exiting && e.opacity > 0.999)
        .filter(|e| e.rect[2] >= 1.0 && e.rect[3] >= 1.0)
        .filter(|e| e.rect[0] >= 0.0 && e.rect[1] >= 0.0)
        .filter(|e| e.rect[0] + e.rect[2] <= w && e.rect[1] + e.rect[3] <= h)
        .map(|e| (e.key.clone().unwrap_or_else(|| e.path.clone()), e.rect))
        .collect()
}

/// The pixels painted inside `rect` (in points): what a hover wash changes.
fn painted_in(gpu: &rune::render::Gpu, rt: &mut Runtime<Desk>, rect: [f32; 4]) -> Vec<u8> {
    crate::test_support::drive::settle(rt);
    let sat = |v: f32| crate::num::sat_u32(v * SCALE);
    let px = (sat(GALLERY.0), sat(GALLERY.1));
    let pixels = crate::ui::offscreen_as_app(gpu, rt, px);
    let at = |v: f32| usize::try_from(sat(v)).expect("on screen");
    let (x0, y0) = (at(rect[0]), at(rect[1]));
    let (x1, y1) = (at(rect[0] + rect[2]), at(rect[1] + rect[3]));
    let (w, h) = (at(GALLERY.0), at(GALLERY.1));
    let stride = w * 4;
    (y0..y1.min(h))
        .flat_map(|y| pixels[y * stride + x0 * 4..y * stride + x1.min(w) * 4].to_vec())
        .collect()
}

/// The hover audit: every row, tab and icon the chrome draws with a press
/// shows the pointer hand under the pointer and washes there. A row that
/// also drags to reorder (a session) shows the open hand instead.
#[test]
fn every_press_target_points_and_washes() {
    let gpu = crate::test_support::gpu();
    let mut rt = window(true);
    rt.update(|d, _| d.pending = None);
    rt.set_srgb_blend(true);
    crate::test_support::drive::settle(&mut rt);
    let targets = press_targets(&rt);
    assert!(targets.len() > 10, "{targets:?}");
    let (mut unpointed, mut unwashed) = (Vec::new(), Vec::new());
    for (key, rect) in targets {
        rt.pointer_move(GALLERY.0 / 2.0, GALLERY.1 - 1.0);
        let before = painted_in(gpu, &mut rt, rect);
        rt.pointer_move(rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        let after = painted_in(gpu, &mut rt, rect);
        if !matches!(rt.cursor(), rune::Cursor::Pointer | rune::Cursor::Grab) {
            unpointed.push((key.clone(), rt.cursor()));
        }
        if after == before {
            unwashed.push(key);
        }
    }
    assert!(unpointed.is_empty(), "no pointer hand: {unpointed:?}");
    assert!(unwashed.is_empty(), "no hover wash: {unwashed:?}");
}
