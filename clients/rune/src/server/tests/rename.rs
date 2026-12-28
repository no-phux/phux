//! Splitting a pane, and new names for what there is.

use phux_core::block::{CloseTarget, Op, PlaceAt, Side};
use rune::TextEdit;

use super::{BUILD, Phone};
use crate::desk::Desk;
use crate::desk::phone::navigation::Held;
use crate::test_support::notice;

impl Phone {
    /// The menu of its shell, on the Sessions page.
    fn holds_its_shell(&mut self) {
        self.does(Desk::open_phone_sessions);
        let (work, shell) = (self.scene.work, self.scene.shell);
        let held = Held::Server(work, CloseTarget::Block(shell));
        let row = format!("phone-two-block-row-{shell}");
        self.rt
            .update(|desk, tx| desk.open_phone_menu(held, row, [60.0, 300.0], tx));
        self.turn();
    }

    /// The sheet has this name, and gets that one.
    fn renames(&mut self, from: &str, to: &str) {
        let tabs = &self.rt.state.connection.tabs;
        assert_eq!(tabs.rename_field.text, from);
        let to = TextEdit::new(to.to_owned());
        self.does(|desk| desk.connection.tabs.rename_field = to);
        self.tap("rename-save");
        assert!(self.rt.state.connection.tabs.renaming.is_none());
    }
}

#[test]
fn a_pane_is_split_from_its_menu() {
    let mut phone = Phone::showing(BUILD);
    let shell = phone.scene.shell;
    phone.holds_its_shell();
    phone.picture("pane-menu");
    drop(phone.scene.asked());
    phone.tap("phone-menu-SplitDown");
    let (_, op) = phone.change();
    let Op::Open { at, .. } = op else {
        panic!("{op:?}");
    };
    let (block, side, share) = (shell, Side::Below, None);
    assert_eq!(at, PlaceAt::Beside { block, side, share });
}

#[test]
fn a_pane_a_tab_and_a_session_get_new_names() {
    let mut phone = Phone::showing(BUILD);
    let (shell, work) = (phone.scene.shell, phone.scene.work);
    phone.holds_its_shell();
    drop(phone.scene.asked());
    phone.tap("phone-menu-Rename");
    phone.picture("rename-pane");
    phone.renames("build", "server");
    let (_, op) = phone.change();
    assert!(matches!(op, Op::BlockRename { block, name, .. }
        if block == shell && name.as_deref() == Some("server")));

    phone.runs("Rename session");
    phone.renames("release", "");
    assert!(phone.scene.asked().0.is_empty(), "a session has a name");
    phone.runs("Rename session");
    phone.renames("release", "ship it");
    let (_, op) = phone.change();
    assert!(
        matches!(op, Op::SessionRename { session, name } if session == work && name == "ship it")
    );

    phone.runs("Rename tab");
    let from = phone.rt.state.connection.tabs.rename_from.clone();
    phone.renames(&from, "logs");
    let (_, op) = phone.change();
    assert!(matches!(op, Op::TabRename { name, .. } if name.as_deref() == Some("logs")));
}

#[test]
fn a_new_name_goes_to_its_computer_or_says_that_it_did_not() {
    let mut phone = Phone::showing(BUILD);
    drop(phone.scene.asked());
    phone.runs("Rename session");
    phone.does(Desk::leave_server);
    phone.renames("release", "ship it");
    let said = notice(&phone.rt.state);
    assert_eq!(said, "Not renamed: that computer is not connected");
}
