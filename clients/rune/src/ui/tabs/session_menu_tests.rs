//! The folded sidebar's tab strip: the first tab at the top with its new
//! tab button, and the session menu at its head that switches sessions.

use phux_protocol::caps::ServerCapabilities;
use phux_protocol::ids::ResourceId;
use rune::Runtime;

use super::session_menu::{BUTTON, KEY};
use crate::desk::Desk;
use crate::test_support::drive::settle;
use crate::test_support::terminal::{Replica, organized};
use crate::test_support::{app, tab};

/// Two sessions, a terminal in each, the first on screen with one tab.
fn two_sessions(sidebar_open: bool) -> (Replica, Runtime<Desk>) {
    let replica = Replica::spread(80, 24, 2, 2, organized(ServerCapabilities::new()));
    let mut desk = replica.window();
    replica.show(&mut desk);
    desk.settings_open = false;
    desk.set_sidebar_open(sidebar_open);
    let mut only = tab(1, true);
    only.resources.push(ResourceId::local(1));
    desk.connection.tabs.list = vec![only];
    let mut rt = app(desk, (1100.0, 720.0), 1.0);
    rt.on_key = Some(Desk::key);
    settle(&mut rt);
    (replica, rt)
}

fn names(rt: &Runtime<Desk>) -> Vec<String> {
    (rt.state.ordered_sessions().iter())
        .map(|s| s.name.clone())
        .collect()
}

fn menu_items(rt: &Runtime<Desk>) -> Vec<String> {
    (rt.elements().into_iter())
        .filter(|e| e.role == "menuitemcheckbox" || e.role == "menuitem")
        .filter_map(|e| e.label)
        .collect()
}

fn press(rt: &mut Runtime<Desk>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} drawn"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

#[test]
fn folding_the_sidebar_with_one_tab_puts_the_strip_and_session_menu_on_top() {
    let (_replica, rt) = two_sessions(false);
    assert!(rt.state.tabs_folded());
    let tab = rt.presented("tab-0").map(|p| p.0);
    let button = rt.presented(BUTTON).map(|p| p.0);
    assert!(rt.find("tab-new").is_some(), "the new tab button");
    let (Some(tab), Some(button)) = (tab, button) else {
        panic!("one tab and the session menu along the top");
    };
    assert!(tab[1] < 50.0 && button[1] < 50.0, "both in the title bar");
    assert!(button[0] + button[2] <= tab[0], "the menu leads the strip");
    let here = rt.state.selected_session_name().unwrap_or_default();
    let node = crate::ui::element(&rt, BUTTON);
    assert_eq!(node.role, "button");
    assert_eq!(
        node.label.as_deref(),
        Some(format!("Session: {here}").as_str())
    );
}

#[test]
fn the_session_menu_lists_every_session_and_switches_to_the_one_picked() {
    let (replica, mut rt) = two_sessions(false);
    let all = names(&rt);
    assert_eq!(all.len(), 2);
    let here = rt.state.selected_session_name().unwrap_or_default();
    let Some(other) = all.iter().find(|n| **n != here).cloned() else {
        panic!("another session: {all:?}");
    };
    assert!(menu_items(&rt).is_empty(), "closed until pressed");
    press(&mut rt, BUTTON);
    assert!(rt.state.pointer.session_menu);
    assert_eq!(
        menu_items(&rt),
        all,
        "every session, in the sidebar's order"
    );
    let row = format!("session-menu-{other}");
    press(&mut rt, &row);
    assert!(!rt.state.pointer.session_menu, "a pick closes the menu");
    let picked = (replica.client.topology())
        .and_then(|t| t.sessions.iter().find(|s| s.name == other).map(|s| s.id));
    assert_eq!(replica.client.selected_session(), picked);
}

#[test]
fn the_session_menu_answers_the_keyboard() {
    let (_replica, mut rt) = two_sessions(false);
    rt.update(|_, tx| tx.focus(BUTTON, true));
    settle(&mut rt);
    assert!(crate::ui::element(&rt, BUTTON).focused);
    rt.key(crate::keys::plain(rune::Key::Text(" ".into())));
    settle(&mut rt);
    assert!(rt.state.pointer.session_menu, "Space opens it");
    assert!(rt.find(&format!("{KEY}-menu")).is_some());
    rt.key(crate::keys::plain(rune::Key::Escape));
    settle(&mut rt);
    assert!(!rt.state.pointer.session_menu, "Escape closes it");
    assert!(
        crate::ui::element(&rt, BUTTON).focused,
        "and gives focus back"
    );
}

#[test]
fn a_docked_sidebar_keeps_its_session_list_and_no_menu() {
    let (_replica, mut rt) = two_sessions(true);
    assert!(rt.state.sidebar_shown());
    assert!(rt.find(BUTTON).is_none());
    assert!(rt.find("tab-0").is_none(), "one tab is the sidebar's row");
    rt.update(|d, _| d.toggle_sidebar());
    settle(&mut rt);
    assert!(rt.find(BUTTON).is_some() && rt.find("tab-0").is_some());
    rt.update(|d, _| d.toggle_sidebar());
    settle(&mut rt);
    assert!(rt.find(BUTTON).is_none());
}
