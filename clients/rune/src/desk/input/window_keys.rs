//! Window controls precede command dispatch and terminal input. Explicit
//! effective chords remain usable from a focused editor; plain typing cannot leak.
use super::{Desk, Shortcut, Tx};

impl Desk {
    pub(super) fn held_control_key(
        &mut self,
        event: &rune::KeyEvent,
        action: Option<Shortcut>,
        tx: &mut Tx,
    ) -> Option<bool> {
        if event.key == rune::Key::Escape && std::mem::take(&mut self.sidebar_peek) {
            tx.blur();
            return Some(true);
        }
        if self.active_composer().is_some() && action.is_none() {
            if event.key == rune::Key::Escape {
                self.close_composer(tx);
            }
            return Some(true);
        }
        if tx.focused().is_some() && action.is_none() {
            if event.key == rune::Key::Escape {
                tx.blur();
                return Some(true);
            }
            return Some(false);
        }
        None
    }

    pub(super) fn command_or_terminal_key(
        &mut self,
        event: &rune::KeyEvent,
        action: Option<Shortcut>,
        tx: &mut Tx,
    ) -> bool {
        if action == Some(Shortcut::ClearSelection) && self.clear_copy_selection() {
            return true;
        }
        if self.copy_mode_key(event, tx) {
            return true;
        }
        if self.native_text_shortcut(event) {
            return false;
        }
        if let Some(action) = action {
            self.shortcut(action, tx);
            return true;
        }
        if self.document_key(event) || self.pane_menu_key(event) || self.exited_key(event) {
            return true;
        }
        self.type_key(event, tx)
    }

    /// Rune handles Menu and Shift+F10 on focused controls. A terminal has
    /// no focused control, so anchor its menu under the text cursor.
    fn pane_menu_key(&mut self, event: &rune::KeyEvent) -> bool {
        let requested = match event.key {
            rune::Key::ContextMenu => event.mods == rune::Mods::NONE,
            rune::Key::Function(10) => event.mods == rune::Mods::SHIFT,
            _ => false,
        };
        if !requested || self.phone.is_some() || self.switching_session() {
            return false;
        }
        let Some([x, y]) = self.cursor_point() else {
            return false;
        };
        self.open_pane_menu(rune::PointerPress { x, y });
        true
    }
}
