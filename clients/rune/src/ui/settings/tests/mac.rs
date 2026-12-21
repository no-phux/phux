//! The Mac's own rows: the quick terminal's privacy, the menu bar icon and
//! opening at login, which the system owns.

use rune::LoginItemStatus;

use super::*;
use crate::ui::keyed;

fn notifications() -> Runtime<Desk> {
    let mut rt = runtime((900.0, 700.0), false);
    rt.update(|d, tx| {
        d.settings_category(Category::Notifications);
        tx.instant();
    });
    rt.frame(1.0);
    rt
}

#[test]
#[cfg(target_os = "macos")]
fn login_item_row_shows_what_the_system_says() {
    let mut rt = notifications();
    rt.update(|d, _| d.settings_ui.login.status = Some(LoginItemStatus::NotFound));
    rt.frame(1.0);
    let tree = rt.accessibility_json();
    let node = keyed(&tree, "set-login-item").expect("the row");
    assert_eq!(node["description"], "Needs the installed app.");
    assert!(states(node).contains(&"disabled"), "{node}");
    rt.update(|d, _| d.settings_ui.login.status = Some(LoginItemStatus::Enabled));
    rt.frame(1.0);
    let tree = rt.accessibility_json();
    let node = keyed(&tree, "set-login-item").expect("the row");
    assert!(states(node).contains(&"checked"), "{node}");
    assert!(!states(node).contains(&"disabled"), "{node}");
}

fn states(node: &rune::rune_json::Value) -> Vec<&str> {
    node["states"].as_array().map_or_else(Vec::new, |states| {
        states
            .iter()
            .filter_map(rune::rune_json::Value::as_str)
            .collect()
    })
}

#[test]
#[cfg(target_os = "macos")]
fn the_menu_bar_icon_is_off_until_chosen_and_the_file_wins() {
    let mut rt = notifications();
    assert!(rt.find("set-menu-bar-icon").is_some());
    assert!(!rt.state.settings.mac.menu_bar_icon);
    rt.update(|d, _| d.toggle_menu_bar_icon());
    assert!(rt.state.settings.mac.menu_bar_icon);
    rt.update(|d, _| {
        d.file.menu_bar_icon = Some(false);
        d.toggle_menu_bar_icon();
    });
    assert!(rt.state.settings.mac.menu_bar_icon, "the file owns it");
    assert_eq!(
        rt.state.config_table().menu_bar_icon,
        Some(true),
        "a chosen icon is copied as a [rune] key"
    );
}

/// The row promises the icon works with the window closed: closing it
/// keeps the app while the icon is up, and quits once it is off.
#[test]
#[cfg(target_os = "macos")]
fn closing_the_window_keeps_the_app_for_the_menu_bar_icon() {
    let mut rt = notifications();
    assert!(
        !rt.state.keeps_running(),
        "no chord and no icon to stay for"
    );
    rt.update(|d, _| d.toggle_menu_bar_icon());
    assert!(rt.state.keeps_running(), "the icon stays up");
    rt.update(|d, _| d.toggle_menu_bar_icon());
    assert!(!rt.state.keeps_running());
}

#[test]
#[cfg(target_os = "macos")]
fn the_quick_terminal_is_private_by_default() {
    let mut rt = runtime((900.0, 700.0), false);
    rt.update(|d, tx| {
        d.quick_fixture(true);
        d.settings_category(Category::Terminal);
        tx.instant();
    });
    rt.frame(1.0);
    assert!(rt.state.settings.mac.quick_terminal_private);
    assert_eq!(rt.state.config_table().quick_terminal_private, None);
    rt.update(|_, tx| tx.scroll_into_view("set-quick-private"));
    rt.frame(1.0);
    assert!(rt.find("set-quick-private").is_some());
    rt.update(|d, _| d.toggle_quick_terminal_private());
    assert!(!rt.state.settings.mac.quick_terminal_private);
    assert_eq!(rt.state.config_table().quick_terminal_private, Some(false));
}
