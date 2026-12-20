//! Where the pane's current agent started, for `phux snapshot --since-agent`.

use libghostty_vt::Terminal as GhosttyTerminal;
use libghostty_vt::grid_ref::TrackedGridRef;
use libghostty_vt::point::{Coordinate, Point, Space};
use libghostty_vt::screen::Screen;
use phux_core::screen::ScreenState;

/// A pin on the cursor's row when the agent registered. It moves with the
/// row as output scrolls it into history.
#[derive(Debug)]
pub(super) struct AgentStart {
    pin: TrackedGridRef<'static>,
    /// The pin is on the alternate screen.
    alternate: bool,
}

/// The part of the screen printed since the agent started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SinceAgent {
    /// History rows at most; `None` when every retained row is newer.
    pub(super) history: Option<u32>,
    /// Viewport rows above this one predate the agent.
    pub(super) blank: u16,
}

impl AgentStart {
    /// Pin the cursor's row; `None` when the terminal cannot say where it is.
    pub(super) fn mark(terminal: &GhosttyTerminal<'static>) -> Option<Self> {
        let y = terminal.cursor_y().ok()?;
        let pin = terminal
            .track_grid_ref(Point::Active(Coordinate {
                x: 0,
                y: u32::from(y),
            }))
            .ok()?;
        let alternate = terminal.active_screen().ok()? == Screen::Alternate;
        Some(Self { pin, alternate })
    }

    /// What `terminal` shows of the agent's output, or `None` when this pin
    /// cannot tell (another terminal, or the agent's alternate screen is
    /// gone).
    pub(super) fn since(&self, terminal: &GhosttyTerminal<'_>) -> Option<SinceAgent> {
        let alternate = terminal.active_screen().ok()? == Screen::Alternate;
        if alternate != self.alternate {
            // Pinned on the primary screen: the agent drew all of the
            // alternate one, which keeps no history.
            return (!self.alternate).then_some(SinceAgent {
                history: Some(0),
                blank: 0,
            });
        }
        // `Err` is a pin from another terminal; `None` a row pruned out of
        // history or wiped by a reset, so everything left came later.
        if self.pin.snapshot(terminal).ok()?.is_none() {
            return Some(SinceAgent {
                history: None,
                blank: 0,
            });
        }
        if let Ok(Some(row)) = self.pin.point(Space::Active) {
            return Some(SinceAgent {
                history: Some(0),
                blank: u16::try_from(row.y).unwrap_or(u16::MAX),
            });
        }
        let row = self.pin.point(Space::History).ok()??;
        let total = u32::try_from(terminal.scrollback_rows().ok()?).unwrap_or(u32::MAX);
        Some(SinceAgent {
            history: Some(total.saturating_sub(row.y)),
            blank: 0,
        })
    }
}

impl SinceAgent {
    /// The history to read for a request of `want` (`None` viewport only,
    /// `Some(0)` all retained rows).
    pub(super) fn history(self, want: Option<u32>) -> Option<u32> {
        match (want, self.history) {
            (None, _) | (Some(_), Some(0)) => None,
            (Some(want), None) => Some(want),
            (Some(0), Some(rows)) => Some(rows),
            (Some(want), Some(rows)) => Some(want.min(rows)),
        }
    }

    /// Clear the viewport rows that predate the agent from a projection read
    /// with `read` history rows.
    pub(super) fn trim(self, screen: &mut ScreenState, read: Option<u32>) {
        for line in screen.lines.iter_mut().take(usize::from(self.blank)) {
            line.clear();
        }
        if let Some(cells) = screen.cells.as_mut() {
            cells.retain(|cell| cell.row >= self.blank);
        }
        if let Some(wrap) = screen.soft_wrap.as_mut() {
            wrap.lines.retain(|row| *row >= u32::from(self.blank));
        }
        // Cut at the agent's start, not at a row window.
        if read.is_some() && read == self.history {
            screen.truncated = false;
            screen.truncated_reason = None;
        }
    }
}
