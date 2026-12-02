//! Scrolled tab strips: reveal the active tab and bound desktop reorder targets.

use crate::desk::{Desk, Grab};
use rune::Tx;

#[derive(Default, Debug)]
pub(super) struct Strip {
    revealed: Option<Revealed>,
    viewport: [f32; 4],
    /// Uncut desktop tab rectangles, by visual index.
    rects: Vec<[f32; 4]>,
}

#[derive(PartialEq, Debug)]
struct Revealed {
    id: [u8; 16],
    label: String,
    /// Desktop widths also depend on the index, tab count and available room.
    desktop_layout: Option<(usize, usize, f32)>,
}

impl Desk {
    pub(crate) const TAB_STRIP: &str = "tabs";

    /// Bring a changed selection or width into view; otherwise leave manual
    /// scrolling alone. This also catches selections made outside the strip.
    pub(crate) fn reveal_active_tab(&mut self, tx: &mut Tx) {
        let tabs = &self.connection.tabs;
        let phone = self.phone.is_some();
        let active = tabs.list.iter().enumerate().find(|(_, tab)| tab.active);
        let now = active.map(|(index, tab)| Revealed {
            id: tab.id,
            label: self.tab_label(tab),
            desktop_layout: (!phone).then_some((index, tabs.list.len(), tabs.room)),
        });
        if now == tabs.strip.revealed {
            return;
        }
        if let Some((index, _)) = active {
            if phone {
                tx.scroll_into_view_in("phone-tabs", crate::ui::element_keys::phone_tab(index));
            } else {
                reveal_desktop_tab(index, tx);
            }
        }
        self.connection.tabs.strip.revealed = now;
    }

    /// On mount, relocation or resize the viewport may expose different
    /// parts of the row, even if selection did not change.
    pub(crate) fn tab_strip_laid_out(&mut self, rect: [f32; 4], tx: &mut Tx) {
        self.connection.tabs.strip.viewport = rect;
        self.refresh_tab_drop_rects();
        if let Some(index) = self.connection.tabs.list.iter().position(|tab| tab.active) {
            reveal_desktop_tab(index, tx);
        }
    }

    pub(crate) fn tab_laid_out(&mut self, index: usize, rect: [f32; 4]) {
        let tabs = &mut self.connection.tabs;
        let Some(tab) = tabs.list.get(index) else {
            return;
        };
        if tabs.strip.rects.len() <= index {
            tabs.strip.rects.resize(index + 1, [0.0; 4]);
        }
        tabs.strip.rects[index] = rect;
        self.connection
            .reorder
            .laid_out(Grab::Tab(tab.id), tab_in_strip(rect, tabs.strip.viewport));
    }

    /// Reapply the clip after a viewport resize or a change in the tab order.
    pub(super) fn refresh_tab_drop_rects(&mut self) {
        let tabs = &mut self.connection.tabs;
        tabs.strip.rects.truncate(tabs.list.len());
        for (index, tab) in tabs.list.iter().enumerate() {
            let rect = tabs.strip.rects.get(index).copied().unwrap_or([0.0; 4]);
            self.connection
                .reorder
                .laid_out(Grab::Tab(tab.id), tab_in_strip(rect, tabs.strip.viewport));
        }
    }
}

fn reveal_desktop_tab(index: usize, tx: &mut Tx) {
    tx.scroll_into_view_in(Desk::TAB_STRIP, format!("tab-{index}"));
}

/// Hidden portions of scrolled tabs must never receive a reorder drop.
fn tab_in_strip([x, y, w, h]: [f32; 4], [left, top, width, height]: [f32; 4]) -> [f32; 4] {
    let start = x.max(left);
    let end = (x + w).min(left + width);
    let upper = y.max(top);
    let lower = (y + h).min(top + height);
    [
        start,
        upper,
        (end - start).max(0.0),
        (lower - upper).max(0.0),
    ]
}
