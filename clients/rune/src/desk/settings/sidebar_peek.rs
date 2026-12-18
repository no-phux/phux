//! The folded sidebar's hover peek: rest the pointer on the window's
//! leading edge and the sidebar floats over the panes; it leaves when the
//! pointer does. A press on the toggle, or Escape, still shows and hides
//! it as before.

use rune::Tx;

use crate::desk::Desk;

/// How long the pointer rests on the edge before the sidebar comes, so a
/// pointer passing through to the next display opens nothing.
const DWELL: f64 = 0.08;

/// Where a hover peek is.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) enum HoverPeek {
    /// No pointer is asking.
    #[default]
    Away,
    /// The pointer is on the edge; the sidebar comes at this clock time.
    Resting(f64),
    /// The sidebar is out because the pointer asked, and goes when it
    /// leaves.
    Out,
}

impl Desk {
    /// Whether the window's leading edge listens for a resting pointer:
    /// a desktop window whose sidebar is folded away.
    pub(crate) fn sidebar_peek_edge(&self) -> bool {
        self.phone.is_none() && self.settings.chrome.hover_peek && !self.sidebar_shown()
    }

    /// The pointer came onto the window's leading edge, or left it.
    pub(crate) fn hover_sidebar_edge(&mut self, over: bool, tx: &mut Tx) {
        match (over, self.views.peek) {
            (true, HoverPeek::Away) if self.sidebar_peek_edge() => {
                let due = self.clock + DWELL;
                self.views.peek = HoverPeek::Resting(due);
                tx.wake_at(due);
            }
            (false, HoverPeek::Resting(_)) => self.views.peek = HoverPeek::Away,
            _ => {}
        }
    }

    /// The pointer came over the floating sidebar, or left it: one the
    /// pointer asked for goes with it.
    pub(crate) fn hover_sidebar(&mut self, over: bool) {
        if !over && self.views.peek == HoverPeek::Out {
            self.views.peek = HoverPeek::Away;
            self.sidebar_peek = false;
        }
    }

    /// The rest on the edge ran its time: the sidebar comes. True when it
    /// did.
    pub(crate) fn pump_sidebar_peek(&mut self) -> bool {
        let HoverPeek::Resting(due) = self.views.peek else {
            return false;
        };
        if self.clock < due {
            return false;
        }
        if !self.sidebar_peek_edge() {
            self.views.peek = HoverPeek::Away;
            return false;
        }
        self.views.peek = HoverPeek::Out;
        self.sidebar_peek = true;
        true
    }
}
