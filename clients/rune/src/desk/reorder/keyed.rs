//! Moving a tab or a session a place at a time, without a drag: the
//! keyboard (`Shortcut::MoveTabLeft` and kin), the palette, and a screen
//! reader's actions on a tab or a session's heading. Each move is the drag's
//! own write and says where the item now stands, or that it did not move
//! when no write went out (offline, or no arrangement to change).

use phux_protocol::ids::SessionKey;
use rune::{LiveRegion, Tx};

use crate::desk::Desk;

/// Where `index` lands `step` (±1) along `len` places, none past an end.
fn stepped(index: usize, step: isize, len: usize) -> Option<usize> {
    let to = index.checked_add_signed(step)?;
    (to < len && to != index).then_some(to)
}

/// What a reader hears after a move: where it went when the write went
/// out, else that `what` stayed put.
fn outcome(sent: bool, what: &str, to: usize, len: usize) -> String {
    if sent {
        format!("Moved to position {} of {len}", to + 1)
    } else {
        format!("{what} not moved")
    }
}

impl Desk {
    /// Move the tab at `index` a place `step` (±1) along the strip.
    pub(crate) fn move_tab_by(&mut self, index: usize, step: isize, tx: &mut Tx) {
        let list = &self.connection.tabs.list;
        let Some(to) = stepped(index, step, list.len()) else {
            return;
        };
        let (from_id, to_id) = (list[index].id, list[to].id);
        let len = list.len();
        let sent = self.move_tab(from_id, to_id);
        tx.announce(outcome(sent, "Tab", to, len), LiveRegion::Polite);
    }

    /// Move the active tab a place `step` (±1) along.
    pub(crate) fn move_active_tab(&mut self, step: isize, tx: &mut Tx) {
        let list = &self.connection.tabs.list;
        if let Some(index) = list.iter().position(|tab| tab.active) {
            self.move_tab_by(index, step, tx);
        }
    }

    /// Move session `key` a place `step` (±1) along the sidebar's order.
    pub(crate) fn move_session_by(&mut self, key: SessionKey, step: isize, tx: &mut Tx) {
        let keys: Vec<_> = (self.ordered_sessions().iter())
            .filter_map(|s| s.key)
            .collect();
        let Some(index) = keys.iter().position(|k| *k == key) else {
            return;
        };
        let Some(to) = stepped(index, step, keys.len()) else {
            return;
        };
        let sent = self.move_session(key, keys[to]);
        tx.announce(outcome(sent, "Session", to, keys.len()), LiveRegion::Polite);
    }

    /// Move the shown terminal's session a place `step` (±1) along.
    pub(crate) fn move_shown_session(&mut self, step: isize, tx: &mut Tx) {
        let Some(shown) = self.shown_layout_owner().cloned() else {
            return;
        };
        let topology = self.connection.topology.as_ref();
        let session = topology.and_then(|t| {
            let id = t.pane(&shown)?.session_id;
            t.sessions.iter().find(|s| s.id == id)?.key
        });
        if let Some(key) = session {
            self.move_session_by(key, step, tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{outcome, stepped};

    #[test]
    fn a_step_stays_inside_the_order() {
        assert_eq!(stepped(0, -1, 3), None);
        assert_eq!(stepped(2, 1, 3), None);
        assert_eq!(stepped(1, 1, 3), Some(2));
        assert_eq!(stepped(1, -1, 3), Some(0));
        assert_eq!(outcome(true, "Tab", 0, 3), "Moved to position 1 of 3");
        assert_eq!(outcome(false, "Tab", 0, 3), "Tab not moved");
    }
}
