use super::*;
use crate::theme::contrast;

#[test]
fn the_bare_window_drops_the_chrome_and_keeps_the_sheets() {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    let mut rt =
        crate::test_support::runtime(desk, view, (900.0, 600.0), rune::Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.presented("sidebar-toggle").is_some());
    rt.update(|d, _| d.bare = Some(crate::desk::bare::Bare::test("tui", "work")));
    rt.frame(1.0);
    assert!(rt.presented("sidebar-toggle").is_none(), "no title bar");
    assert!(rt.presented("sidebar-host").is_none(), "no sidebar");
    let stage = rt.presented("stage").expect("the pane").0;
    assert!(stage[2] >= 900.0 - 0.5, "edge to edge: {stage:?}");
    rt.update(|d, _| d.settings_open = true);
    rt.frame(2.0);
    assert!(
        rt.presented("settings-close").is_some(),
        "sheets still show"
    );
    // With nothing connected, the chord again simply leaves.
    rt.update(|d, _| d.toggle_bare());
    rt.frame(3.0);
    assert!(rt.presented("sidebar-toggle").is_some());
}

/// The grid the terminal UI's session is created at is the grid its pane
/// gets: the chrome-less stage less the pane's padding, as the view lays it
/// out. The bare root reports the window's size like the chromed one, so a
/// drag of the window's corner is throttled there too.
#[test]
fn the_bare_windows_grid_is_the_one_its_stage_lays_out() {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.bare = Some(crate::desk::bare::Bare::test("tui", "work"));
    let mut rt =
        crate::test_support::runtime(desk, view, (900.0, 600.0), rune::Env::new(false, 1.0));
    rt.frame(0.0);
    // A layout is reported to the frame after it.
    rt.frame(1.0);
    assert!(rt.presented("sidebar-toggle").is_none(), "born bare");
    let reported = rt.state.window_w;
    assert!(
        (reported - 900.0).abs() < 0.5,
        "the bare root reports the window's size: {reported}"
    );
    let Some((stage, _)) = rt.presented("stage") else {
        panic!("the bare stage")
    };
    let metrics = rt.state.metrics();
    let laid_out = metrics.fit([stage[2] - 2.0 * PAD, stage[3] - 2.0 * PAD]);
    assert_eq!(rt.state.bare_grid(), Some(laid_out));
}

/// A terminal UI still being made takes nothing from the window it is
/// about to leave: that session keeps its chrome, and so its sizes.
#[test]
fn the_window_keeps_its_chrome_until_the_terminal_ui_is_on_screen() {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    let mut rt =
        crate::test_support::runtime(desk, view, (900.0, 600.0), rune::Env::new(false, 1.0));
    rt.frame(0.0);
    // Once more, so the sidebar has the window's width to dock at.
    rt.frame(1.0);
    let Some((chromed, _)) = rt.presented("stage") else {
        panic!("the stage")
    };
    rt.update(|d, _| d.bare = Some(crate::desk::bare::Bare::test_creating("tui", "work")));
    rt.frame(2.0);
    assert!(rt.presented("sidebar-toggle").is_some(), "chrome stays");
    let Some((creating, _)) = rt.presented("stage") else {
        panic!("the stage")
    };
    assert_eq!(creating, chromed, "and the panes keep their room");
}

#[test]
fn the_system_appearance_clears_the_bars_too() {
    // WCAG AA for every word-carrying ink (D4).
    const TEXT_FLOOR: f32 = 4.5;
    for dark in [true, false] {
        let t = tokens_for(dark, None);
        let r = &t.roles;
        let readable = [
            ("text", r.text.text),
            ("dim", r.text.dim),
            ("failed", r.status.failed),
            ("done", r.status.done),
            ("bell", r.status.bell),
            ("working", r.status.working),
            ("needs you", r.status.needs_you),
        ];
        for ground in [r.layer.ground, r.layer.sidebar, r.layer.raised] {
            for (role, ink) in readable {
                let got = contrast(ink.paint(), ground.paint());
                assert!(got >= TEXT_FLOOR, "{role}, dark {dark}: {got}");
            }
        }
    }
}

/// Every chrome control that runs a command shows that command's chord in
/// its tooltip, from the window's own keymap: a rebound chord follows.
#[test]
fn chrome_tooltips_carry_effective_chords() {
    use crate::keys::{Keymap, Shortcut};
    // Each control, its command, and whether it shows with the sidebar
    // open: the strip's new-tab button is in the title bar only while the
    // sidebar is folded, and the search and the inbox only in the sidebar.
    const CHROME: &[(&str, Shortcut, Option<bool>)] = &[
        ("sidebar-search", Shortcut::Palette, Some(true)),
        ("inbox-button", Shortcut::Inbox, Some(true)),
        ("sidebar-toggle", Shortcut::ToggleSidebar, None),
        ("settings-button", Shortcut::Settings, None),
        ("tab-new", Shortcut::NewTerminal, Some(false)),
    ];
    let bound = std::collections::BTreeMap::from([("ctrl+alt+u".to_owned(), "inbox".to_owned())]);
    let rebound = Keymap::new(&bound, true);
    assert_ne!(
        rebound.keycaps(Shortcut::Inbox),
        Keymap::default().keycaps(Shortcut::Inbox),
        "the rebound case shows another chord"
    );
    let cases = [Keymap::default(), rebound]
        .into_iter()
        .flat_map(|keys| [(keys.clone(), true), (keys, false)]);
    for (keys, sidebar) in cases {
        let mut desk = crate::test_support::settings_window();
        desk.settings_open = false;
        desk.sidebar_open = sidebar;
        desk.features.keys = keys.clone();
        desk.connection.tabs.list = (1..=2)
            .map(|n| crate::desk::Tab {
                id: [n; 16],
                name: format!("tab {n}"),
                resources: vec![phux_protocol::ids::ResourceId::local(u32::from(n))],
                active: n == 1,
                stacked: Vec::new(),
                locked: false,
            })
            .collect();
        let env = rune::Env::new(false, 1.0);
        let mut rt = crate::test_support::runtime(desk, view, (1100.0, 700.0), env);
        rt.frame(0.0);
        for (key, action, with) in CHROME {
            if with.is_some_and(|with| with != sidebar) {
                continue;
            }
            let caps = keys.keycaps(*action);
            assert!(!caps.is_empty(), "{key}: {action:?} has a chord");
            let help = crate::ui::element(&rt, key).help.unwrap_or_default();
            for cap in &caps {
                assert!(help.contains(cap.as_str()), "{key}: {help:?} lacks {cap}");
            }
        }
    }
}
