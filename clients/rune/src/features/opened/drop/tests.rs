//! Folders dragged in from Finder over the window: where the tabs are
//! (the title bar's lane, or the tab row) opens a tab at each, the
//! sidebar's sessions a session; anything else passes.

use std::path::PathBuf;

use phux_config_core::rune::{TabBar, TitleBar};
use rune::Runtime;

use super::super::At;
use crate::desk::{Desk, Tab};

/// A folder of its own for `tag`, with a file in it.
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phux-dropped-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), "").unwrap();
    dir
}

fn tab(i: u8, active: bool) -> Tab {
    Tab {
        locked: false,
        id: [i; 16],
        name: format!("tab {i}"),
        resources: Vec::new(),
        active,
    }
}

/// A wide window, its sidebar docked when `sidebar`, else two tabs in the
/// title bar.
fn window(sidebar: bool) -> Runtime<Desk> {
    shown(sidebar, 2, TabBar::Auto)
}

/// A wide window with `tabs` tabs, its tab bar at `bar`.
fn shown(sidebar: bool, tabs: u8, bar: TabBar) -> Runtime<Desk> {
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = sidebar;
    desk.settings.tab_bar = bar;
    desk.connection.tabs.list = (0..tabs).map(|i| tab(i, i == 0)).collect();
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        (1100.0, 600.0),
        rune::Env::new(false, 1.0),
    );
    for frame in 0..4 {
        rt.frame(f64::from(frame));
    }
    rt
}

fn centre(rt: &Runtime<Desk>, key: &str) -> (f32, f32) {
    let ([x, y, w, h], _) = rt.presented(key).unwrap_or_else(|| panic!("no {key}"));
    (x + w / 2.0, y + h / 2.0)
}

fn waiting(rt: &Runtime<Desk>) -> &[(At, PathBuf)] {
    &rt.state.features.opened.folders
}

#[test]
fn a_folder_dropped_on_the_tab_strip_opens_a_tab_there() {
    let dir = scratch("tabs");
    let mut rt = window(false);
    let at = centre(&rt, Desk::TAB_STRIP);
    rt.drag_files(vec![dir.clone()], Some(at));
    rt.frame(0.1);
    assert_eq!(rt.drop_hovered().as_deref(), Some("titlebar-lane"));
    assert_eq!(rt.state.features.opened.hover, Some(At::Tab), "outlined");
    // A file and its folder are one folder: one tab.
    rt.drop_files(vec![dir.join("notes.txt"), dir.clone()], Some(at));
    rt.frame(0.2);
    assert_eq!(waiting(&rt), [(At::Tab, dir.clone())]);
    assert_eq!(rt.state.features.opened.hover, None, "the outline goes");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A new window has one tab and so no strip: the title bar's lane, which
/// names the session there, still takes the folder as a tab.
#[test]
fn a_folder_dropped_on_a_one_tab_title_bar_opens_a_tab_there() {
    let dir = scratch("one-tab");
    let mut rt = shown(false, 1, TabBar::Auto);
    assert!(rt.presented(Desk::TAB_STRIP).is_none(), "no strip yet");
    let at = centre(&rt, "titlebar-lane");
    rt.drag_files(vec![dir.clone()], Some(at));
    rt.frame(0.1);
    assert_eq!(rt.drop_hovered().as_deref(), Some("titlebar-lane"));
    rt.drop_files(vec![dir.clone()], Some(at));
    rt.frame(0.2);
    assert_eq!(waiting(&rt), [(At::Tab, dir.clone())]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Wherever the tabs sit and whatever stands for the title bar, one tab or
/// two, there is somewhere along the window's edge that takes a folder as
/// a tab.
#[test]
fn every_tab_bar_and_title_bar_takes_a_folder_as_a_tab() {
    let dir = scratch("bars");
    let cases = [
        // The bottom row is closed with one tab; the title bar takes it.
        (TitleBar::Shown, TabBar::Bottom, 1, "titlebar-lane"),
        (TitleBar::Shown, TabBar::Bottom, 2, "tab-bar-bottom"),
        (TitleBar::Shown, TabBar::Hidden, 1, "titlebar-lane"),
        (TitleBar::Hidden, TabBar::Top, 1, "tab-bar-top"),
        (TitleBar::Hidden, TabBar::Top, 2, "tab-bar-top"),
        (TitleBar::Hidden, TabBar::Bottom, 1, "window-drag"),
    ];
    for (title_bar, tab_bar, tabs, key) in cases {
        let mut rt = shown(false, tabs, tab_bar);
        rt.update(|d, _| d.settings.title_bar = title_bar);
        for frame in 4..8 {
            rt.frame(f64::from(frame));
        }
        let at = centre(&rt, key);
        rt.drop_files(vec![dir.clone()], Some(at));
        rt.frame(8.0);
        let case = format!("{title_bar:?} title bar, {tab_bar:?} tabs, {tabs} tab(s)");
        assert_eq!(waiting(&rt), [(At::Tab, dir.clone())], "{case}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_folder_dropped_on_the_sidebar_opens_a_session_there() {
    let dir = scratch("sessions");
    let mut rt = window(true);
    let at = centre(&rt, "sidebar-scroll");
    rt.drag_files(vec![dir.clone()], Some(at));
    rt.frame(0.1);
    assert_eq!(rt.state.features.opened.hover, Some(At::Session));
    rt.drop_files(vec![dir.clone()], Some(at));
    rt.frame(0.2);
    assert_eq!(waiting(&rt), [(At::Session, dir.clone())]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_drag_with_no_folder_or_over_another_machine_passes_by() {
    let dir = scratch("elsewhere");
    let mut rt = window(false);
    let at = centre(&rt, "titlebar-lane");
    let missing = dir.join("gone").join("away");
    rt.drag_files(vec![missing.clone()], Some(at));
    rt.frame(0.1);
    assert_eq!(rt.state.features.opened.hover, None, "nothing to open");
    rt.drop_files(vec![missing], Some(at));
    rt.frame(0.2);
    assert!(waiting(&rt).is_empty());
    rt.update(|d, _| d.machines.current = Some("build-box".into()));
    rt.frame(0.3);
    rt.drop_files(vec![dir.clone()], Some(at));
    rt.frame(0.4);
    assert!(waiting(&rt).is_empty(), "the folder is on this Mac");
    std::fs::remove_dir_all(&dir).unwrap();
}
