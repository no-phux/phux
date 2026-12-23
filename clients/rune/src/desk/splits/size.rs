//! The size a new pane will have, asked for with its spawn.

use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_design::tokens::SPACE;
use phux_protocol::ids::ResourceId;

use crate::desk::Desk;
use crate::ui::PAD;

impl Desk {
    /// The cells the new half of `target` will get once split along `dir`,
    /// so its program starts at that size rather than the server's default
    /// and then redraws for a resize, as the terminal UI's splits do. `None`
    /// while zoomed: the zoomed pane's area isn't the one it splits.
    pub(super) fn split_spawn_size(
        &self,
        target: &ResourceId,
        dir: SplitDir,
    ) -> Option<(u16, u16)> {
        if self.tab_zoomed(target) {
            return None;
        }
        let [w, h] = self.connection.areas.get(target).copied()?;
        let half = |grid: f32| (grid + 2.0 * PAD - SPACE.card_gap) / 2.0 - 2.0 * PAD;
        let area = match dir {
            SplitDir::Horizontal => [half(w), h],
            SplitDir::Vertical => [w, half(h)],
        };
        self.spawn_size(area)
    }

    /// A tab's terminal fills the terminal area inside its card's padding:
    /// the split tree's, or the one pane's grid when there is no split.
    pub(in crate::desk) fn tab_spawn_size(&self) -> Option<(u16, u16)> {
        let area = match &self.connection.layout {
            Some(LayoutNode::Split { .. }) => self
                .split_area()
                .map(|[w, h]| [w - 2.0 * PAD, h - 2.0 * PAD]),
            _ => self
                .connection
                .shown
                .as_ref()
                .and_then(|s| self.connection.areas.get(&s.resource).copied()),
        }?;
        self.spawn_size(area)
    }

    fn spawn_size(&self, area: [f32; 2]) -> Option<(u16, u16)> {
        (area[0] >= 1.0 && area[1] >= 1.0).then(|| self.metrics().fit(area))
    }
}
