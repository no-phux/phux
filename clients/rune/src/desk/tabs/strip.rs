//! Scrolled tab strips: reveal the active tab and bound desktop reorder targets.

use crate::desk::Desk;
use rune::Tx;

#[derive(Default, Debug)]
pub(super) struct Strip {
    revealed: Option<Revealed>,
    /// When (app clock) the strip last came or went.
    moved: Option<f64>,
}

#[derive(PartialEq, Debug)]
struct Revealed {
    id: [u8; 16],
    label: String,
}

impl Desk {
    /// Bring a changed selection or width into view; otherwise leave manual
    /// scrolling alone. This also catches selections made outside the strip.
    pub(crate) fn reveal_active_tab(&mut self, tx: &mut Tx) {
        let tabs = &self.connection.tabs;
        let active = tabs.list.iter().enumerate().find(|(_, tab)| tab.active);
        let now = active.map(|(_, tab)| Revealed {
            id: tab.id,
            label: self.tab_label(tab),
        });
        if now == tabs.strip.revealed {
            return;
        }
        if let Some((index, _)) = active {
            tx.scroll_into_view_in("phone-tabs", crate::ui::element_keys::phone_tab(index));
        }
        self.connection.tabs.strip.revealed = now;
    }

    /// Whether there is more than one tab to show.
    pub(crate) const fn has_tab_strip(&self) -> bool {
        self.connection.tabs.list.len() > 1
    }

    /// Note when the strip comes or goes as the list changes.
    pub(crate) const fn note_tab_strip(&mut self, shown: bool) {
        if shown != self.has_tab_strip() {
            self.connection.tabs.strip.moved = Some(self.clock);
        }
    }
}

#[cfg(test)]
mod tests {}
