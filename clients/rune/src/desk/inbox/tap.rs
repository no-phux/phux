//! A tap on an Inbox item.

use rune::Tx;

use super::super::Desk;
use crate::inbox::Item;

impl Desk {
    /// Picks the item. A phone has no Return to open a pane with, so a
    /// waiting pane with nothing to answer here opens on the tap instead.
    pub fn tap_item(&mut self, index: usize, tx: &mut Tx) {
        self.pick_item(index, tx);
        if self.phone.is_some()
            && let Some(Item::Terminal(waiting)) = self.picked_item()
            && waiting
                .ask
                .is_none_or(|ask| ask.typed() && !ask.answerable())
        {
            self.submit_picked(tx);
        }
    }
}
