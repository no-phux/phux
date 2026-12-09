//! The pane menu's Copy reads the selection, and the families which-key
//! names its nested groups by.

use super::MenuEntry;
use crate::keys::Shortcut;

/// Whether the pane menu's Copy row can be picked.
fn copy_offered(desk: &crate::desk::Desk) -> bool {
    let copy = (desk.context_entries().into_iter()).find_map(|entry| match entry {
        MenuEntry::Row(row) if row.pick == super::Pick::Command(Shortcut::Copy) => Some(row),
        _ => None,
    });
    !copy.expect("a Copy row").disabled
}

#[test]
fn copy_is_offered_once_something_is_selected() {
    let (_client, mut rt) = crate::test_support::input_fixture_showing("hello world");
    let at = rune::PointerPress { x: 40.0, y: 40.0 };
    rt.frame(0.0);
    rt.update(move |d, _| d.open_pane_menu(at));
    assert!(!copy_offered(&rt.state), "nothing selected yet");
    rt.update(|d, _| d.close_menu());
    rt.update(|d, tx| d.shortcut(Shortcut::SelectAll, tx));
    rt.frame(0.1);
    rt.update(move |d, _| d.open_pane_menu(at));
    assert!(copy_offered(&rt.state), "the selection copies");
}

#[test]
fn a_command_s_family_is_its_menu_bar_menu() {
    let desk = crate::test_support::window();
    assert_eq!(desk.command_family(Shortcut::NextTab), Some("Window"));
    assert_eq!(desk.command_family(Shortcut::SplitRight), Some("Terminal"));
    assert_eq!(desk.command_family(Shortcut::FindNext), Some("Edit"));
    assert_eq!(
        desk.command_family(Shortcut::Settings),
        None,
        "the app menu"
    );
}
