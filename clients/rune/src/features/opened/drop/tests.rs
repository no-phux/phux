//! Folders dragged in from Finder over the window: the tab strip opens a
//! tab at each, the sidebar's sessions a session; anything else passes.

use std::path::PathBuf;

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
    let mut desk = crate::test_support::settings_window();
    desk.settings_open = false;
    desk.sidebar_open = sidebar;
    desk.connection.tabs.list = vec![tab(0, true), tab(1, false)];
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
    let at = centre(&rt, "tab-strip-drop");
    rt.drag_files(vec![dir.clone()], Some(at));
    rt.frame(0.1);
    assert_eq!(rt.drop_hovered().as_deref(), Some("tab-strip-drop"));
    assert_eq!(rt.state.features.opened.hover, Some(At::Tab), "outlined");
    // A file and its folder are one folder: one tab.
    rt.drop_files(vec![dir.join("notes.txt"), dir.clone()], Some(at));
    rt.frame(0.2);
    assert_eq!(waiting(&rt), [(At::Tab, dir.clone())]);
    assert_eq!(rt.state.features.opened.hover, None, "the outline goes");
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
    let at = centre(&rt, "tab-strip-drop");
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
