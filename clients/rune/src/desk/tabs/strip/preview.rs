//! A tab's hover preview: rest the pointer on a tab and a small card about
//! what runs in it comes under it; it goes when the pointer leaves the tab
//! or presses it. Once one shows, the next tab the pointer reaches shows
//! its own at once, as native tooltips do.

use rune::Tx;

use crate::desk::Desk;

/// How long the pointer rests on a tab before its preview comes, so a
/// pointer crossing the strip opens nothing.
const DWELL: f64 = 0.75;

/// How long after a preview goes with the pointer the next tab reached
/// still shows its own at once: the gap a pointer crosses between tabs.
const WARM: f64 = 0.5;

/// Where a tab's hover preview is, by the tab's id.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(in crate::desk) enum Preview {
    /// No pointer is asking.
    #[default]
    Away,
    /// The pointer rests on the tab; its preview comes at this clock time.
    Resting([u8; 16], f64),
    /// The tab's preview shows.
    Shown([u8; 16]),
    /// A preview went as the pointer left its tab; until this clock time
    /// the next tab reached shows its own without a rest.
    Warm(f64),
    /// The tab was pressed or dragged: no preview until the pointer leaves.
    Held([u8; 16]),
}

impl Preview {
    /// The pointer came onto `tab` at `now`.
    fn entered(self, tab: [u8; 16], now: f64) -> Self {
        match self {
            Self::Shown(_) => Self::Shown(tab),
            Self::Warm(until) if now < until => Self::Shown(tab),
            Self::Held(held) | Self::Resting(held, _) if held == tab => self,
            _ => Self::Resting(tab, now + DWELL),
        }
    }

    /// The pointer left `tab` at `now`. Another tab's state stands: the
    /// pointer may have reached it first.
    fn left(self, tab: [u8; 16], now: f64) -> Self {
        match self {
            Self::Shown(shown) if shown == tab => Self::Warm(now + WARM),
            Self::Resting(held, _) | Self::Held(held) if held == tab => Self::Away,
            _ => self,
        }
    }
}

impl Desk {
    /// The pointer came onto the tab `id`, or left it.
    pub(crate) fn hover_tab(&mut self, id: [u8; 16], over: bool, tx: &mut Tx) {
        let wanted = self.settings.chrome.tab_previews;
        let preview = &mut self.connection.tabs.strip.preview;
        *preview = if over && wanted {
            preview.entered(id, self.clock)
        } else {
            preview.left(id, self.clock)
        };
        if let Preview::Resting(_, due) = *preview {
            tx.wake_at(due);
        }
    }

    /// The tab `id` was pressed or taken hold of: its preview goes, and
    /// stays away while the pointer is on it.
    pub(crate) const fn hold_tab_preview(&mut self, id: [u8; 16]) {
        self.connection.tabs.strip.preview = Preview::Held(id);
    }

    /// The tab whose preview shows, if one does.
    pub(crate) fn tab_preview(&self) -> Option<[u8; 16]> {
        match self.connection.tabs.strip.preview {
            Preview::Shown(id) if self.tab_index(id).is_some() => Some(id),
            _ => None,
        }
    }

    /// Show the tab `id`'s preview now, as a rest on it would: for a
    /// gallery frame, which runs no poll to keep the rest's time.
    #[cfg(test)]
    pub(crate) const fn show_tab_preview(&mut self, id: [u8; 16]) {
        self.connection.tabs.strip.preview = Preview::Shown(id);
    }

    /// A rest on a tab ran its time: its preview comes. True when it did.
    pub(crate) fn pump_tab_preview(&mut self) -> bool {
        let Preview::Resting(id, due) = self.connection.tabs.strip.preview else {
            return false;
        };
        if self.clock < due {
            return false;
        }
        let here = self.has_tab_strip() && self.tab_index(id).is_some();
        self.connection.tabs.strip.preview = if here {
            Preview::Shown(id)
        } else {
            Preview::Away
        };
        here
    }
}

#[cfg(test)]
mod tests {
    use super::{DWELL, Preview, WARM};

    const A: [u8; 16] = [1; 16];
    const B: [u8; 16] = [2; 16];

    #[test]
    fn a_rest_waits_and_a_warm_strip_shows_the_next_tab_at_once() {
        let resting = Preview::Away.entered(A, 1.0);
        assert_eq!(resting, Preview::Resting(A, 1.0 + DWELL));
        assert_eq!(resting.left(A, 1.2), Preview::Away, "a pass is no rest");
        // From one shown tab to the next, in either order of events.
        let shown = Preview::Shown(A);
        assert_eq!(shown.entered(B, 3.0).left(A, 3.0), Preview::Shown(B));
        let warm = shown.left(A, 3.0);
        assert_eq!(warm, Preview::Warm(3.0 + WARM));
        assert_eq!(warm.entered(B, 3.1), Preview::Shown(B));
        assert_eq!(
            warm.entered(B, 3.0 + WARM + 0.1),
            Preview::Resting(B, 3.0 + WARM + 0.1 + DWELL),
            "a cold strip rests again"
        );
        // A press holds it off until the pointer leaves.
        let held = Preview::Held(A);
        assert_eq!(held.entered(A, 4.0), held);
        assert_eq!(held.left(A, 4.0), Preview::Away);
    }
}
