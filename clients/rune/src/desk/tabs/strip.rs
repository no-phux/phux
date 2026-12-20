//! Scrolled tab strips: reveal the active tab and bound desktop reorder targets.

use crate::desk::{Desk, Grab};
use phux_config_core::rune::{TabBar, TitleBar};
use rune::Tx;

/// How long the panes ride the drawer spring after the strip comes or
/// goes: its whole travel, as the sidebar's fold allows.
const MOVING: f64 = 0.5;

#[derive(Default, Debug)]
pub(super) struct Strip {
    revealed: Option<Revealed>,
    viewport: [f32; 4],
    /// Uncut desktop tab rectangles, by visual index.
    rects: Vec<[f32; 4]>,
    /// When (app clock) the strip last came or went.
    moved: Option<f64>,
    /// The hover preview under a tab (`strip/preview.rs`).
    preview: preview::Preview,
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

    /// A folded sidebar keeps the first tab and its new-tab button in place.
    pub(crate) fn has_tab_strip(&self) -> bool {
        let count = self.connection.tabs.list.len();
        count > 1 || (count == 1 && self.tabs_folded())
    }

    /// Open or close the session menu at the head of a folded strip.
    pub(crate) const fn toggle_session_menu(&mut self) {
        self.pointer.session_menu = !self.pointer.session_menu;
    }

    /// The session menu's pick: close it and go to the session `name`.
    pub(crate) fn pick_session_menu(&mut self, name: &str) {
        self.pointer.session_menu = false;
        self.show_session(name);
    }

    /// Note when the strip comes or goes as the list changes.
    pub(crate) fn note_tab_strip(&mut self, shown: bool) {
        if shown != self.has_tab_strip() {
            self.connection.tabs.strip.moved = Some(self.clock);
        }
    }

    /// Whether the tabs' own row opened or closed a moment ago, pushing
    /// the panes: they then move on its drawer spring, as one with it.
    pub fn tab_strip_moving(&self) -> bool {
        let own_row = match self.tab_bar() {
            TabBar::Bottom => true,
            TabBar::Top => self.title_bar() == TitleBar::Hidden,
            _ => false,
        };
        own_row && (self.connection.tabs.strip.moved).is_some_and(|at| self.clock - at < MOVING)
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

    pub(in crate::desk) fn strip_tab_x(&self, grab: Grab) -> Option<f32> {
        let Grab::Tab(id) = grab else { return None };
        let tabs = &self.connection.tabs;
        let index = self.tab_index(id)?;
        tabs.strip.rects.get(index).map(|rect| rect[0])
    }

    /// How wide the strip's tab at `index` last laid out, uncut by the
    /// strip's scroll.
    pub(crate) fn tab_width(&self, index: usize) -> Option<f32> {
        (self.connection.tabs.strip.rects.get(index)).map(|rect| rect[2])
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
    pub(in crate::desk) fn refresh_tab_drop_rects(&mut self) {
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

mod preview;

#[cfg(test)]
mod tests {
    use crate::test_support::tab;
    use phux_config_core::rune::TabBar;

    #[test]
    fn the_panes_ride_the_drawer_only_while_the_row_moves() {
        let mut desk = crate::test_support::window();
        desk.clock = 10.0;
        desk.connection.tabs.list = vec![tab(0, true), tab(1, false)];
        desk.note_tab_strip(false);
        // The title bar holds the strip: nothing under it moves.
        assert!(!desk.tab_strip_moving());
        desk.settings.tab_bar = TabBar::Bottom;
        assert!(desk.tab_strip_moving(), "its own row pushes the panes");
        desk.clock = 10.6;
        assert!(!desk.tab_strip_moving(), "and lets them go once it lands");
        desk.clock = 11.0;
        desk.note_tab_strip(true);
        assert!(!desk.tab_strip_moving(), "a third tab moves no row");
    }
}
