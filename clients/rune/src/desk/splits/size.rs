//! The size a new pane will have, asked for with its spawn.

use phux_client_core::layout::SplitDir;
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

    /// A tab's terminal fills what the one on screen does.
    pub(in crate::desk) fn tab_spawn_size(&self) -> Option<(u16, u16)> {
        let shown = self.connection.shown.as_ref()?;
        self.spawn_size(self.connection.areas.get(&shown.resource).copied()?)
    }

    fn spawn_size(&self, area: [f32; 2]) -> Option<(u16, u16)> {
        (area[0] >= 1.0 && area[1] >= 1.0).then(|| self.metrics().fit(area))
    }
}
