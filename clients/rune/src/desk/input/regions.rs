//! Focus Next Region (⌃F6) and Focus Previous Region (⌃⇧F6): the keyboard
//! moves among the window's landmarks — the sessions sidebar, the tabs, the
//! terminals — as it does among a Mac app's panes, without a Tab through
//! every row on the way.
//!
//! Only regions that are drawn are stops: a folded sidebar and a strip of
//! one tab are skipped. The terminals are always one, and reaching them gives
//! the keyboard back to the shown terminal.

use rune::Tx;

use super::Desk;
use crate::ui::element_keys;

/// A landmark the keyboard can land in, in the window's reading order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Region {
    Sidebar,
    Tabs,
    Terminals,
}

const ORDER: [Region; 3] = [Region::Sidebar, Region::Tabs, Region::Terminals];

/// The keys a sidebar control is keyed by (`ui::element_keys`).
const SIDEBAR_KEYS: [&str; 8] = [
    "sidebar-",
    "session-",
    "select-session-",
    "satellite-session-",
    "select-satellite-",
    "fold-",
    "group-",
    "host-",
];

/// The region holding the control keyed `focused`; none is the terminals'.
pub(crate) fn region_of(focused: Option<&str>) -> Region {
    let Some(key) = focused else {
        return Region::Terminals;
    };
    if SIDEBAR_KEYS.iter().any(|p| key.starts_with(p)) {
        Region::Sidebar
    } else if key.starts_with("tab-") || key == Desk::TAB_STRIP {
        Region::Tabs
    } else {
        Region::Terminals
    }
}

impl Desk {
    /// Whether `region` is drawn, so a step may land in it.
    fn region_shown(&self, region: Region) -> bool {
        match region {
            Region::Sidebar => self.sidebar_shown(),
            Region::Tabs => {
                self.has_tab_strip() && self.tab_bar() != phux_config_core::rune::TabBar::Hidden
            }
            Region::Terminals => true,
        }
    }

    /// The next drawn region `step` (±1) along from `from`, wrapping.
    fn region_after(&self, from: Region, step: isize) -> Region {
        let at = ORDER.iter().position(|r| *r == from).unwrap_or(0);
        let mut index = at;
        for _ in 0..ORDER.len() {
            index = crate::num::stepped(index, step, ORDER.len());
            if self.region_shown(ORDER[index]) {
                return ORDER[index];
            }
        }
        Region::Terminals
    }

    /// Move the keyboard to the next landmark `step` (±1) along.
    pub(super) fn focus_region(&mut self, step: isize, tx: &mut Tx) {
        let to = self.region_after(region_of(tx.focused()), step);
        match to {
            Region::Sidebar => self.focus_sidebar(tx),
            Region::Tabs => {
                let list = &self.connection.tabs.list;
                let index = list.iter().position(|tab| tab.active).unwrap_or(0);
                self.focus_chrome(element_keys::tab(index), tx);
            }
            Region::Terminals => tx.blur(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Region, region_of};

    #[test]
    fn a_focused_control_is_in_its_landmark() {
        assert_eq!(region_of(None), Region::Terminals);
        assert_eq!(region_of(Some("sidebar-row-l1")), Region::Sidebar);
        assert_eq!(region_of(Some("select-session-3")), Region::Sidebar);
        assert_eq!(region_of(Some("tab-2")), Region::Tabs);
        assert_eq!(region_of(Some("find-field")), Region::Terminals);
    }
}
