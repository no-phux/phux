//! Read-only checkout changes: state and request correlation, presentation,
//! and the sheet that draws them.

use rune::{El, KeyEvent, Tx};

use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::ui::tokens::Tokens;

mod controller;
mod presentation;
mod view;

pub(crate) use controller::Changes;

/// The Changes sheet's seam: open over the panes, with its own keys.
pub(crate) struct Hooks;

impl crate::features::Feature for Hooks {
    fn sheet_open(&self, desk: &Desk) -> bool {
        desk.connection.changes.open
    }

    fn sheet(&self, desk: &Desk, t: &Tokens) -> Option<El> {
        Some(view::view(desk, t))
    }

    fn sheet_key(&self, desk: &mut Desk, event: &KeyEvent, action: Option<Shortcut>, tx: &mut Tx) {
        desk.changes_key(event, action, tx);
    }

    fn sheet_command(&self, desk: &mut Desk, action: Shortcut, tx: &mut Tx) {
        desk.changes_selection(action, tx);
    }
}
