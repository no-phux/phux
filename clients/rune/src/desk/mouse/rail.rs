//! The history rail's thumb: where it sits, the part of a row a trackpad
//! or a wheel's travel has drawn included.

use phux_client_runtime::publication::Scrollbar;
use phux_protocol::ids::ResourceId;

use super::super::Desk;

/// Where a history thumb sits on its track, in points from the top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Thumb {
    /// Its length.
    pub(crate) len: f32,
    /// Its top.
    pub(crate) top: f32,
}

impl Thumb {
    /// The thumb for `bar` on a `track` points tall, at least `least` long,
    /// with `glide` of a row drawn past the view's first row.
    pub(crate) fn of(bar: Scrollbar, glide: f32, track: f32, least: f32) -> Self {
        let len = (bar.len as f32 / bar.total.max(1) as f32 * track).clamp(least.min(track), track);
        // Not at the tail, so there is history above or below to travel.
        let rows = bar.total.saturating_sub(bar.len).max(1) as f32;
        let span = track - len;
        let top = ((bar.offset as f32 + glide) / rows * span).clamp(0.0, span);
        Self { len, top }
    }
}

impl Desk {
    /// `terminal`'s history thumb on its pane's track, while it is scrolled
    /// back.
    pub(crate) fn rail_thumb(&self, terminal: &ResourceId, least: f32) -> Option<Thumb> {
        let client = self.connection.client.as_ref()?;
        let frame = client.acquire_view(self.view_of(terminal)?)?;
        let track = self.pane_area(terminal)?[1];
        let bar = frame.scrollbar;
        (!bar.at_tail() && bar.total > 0)
            .then(|| Thumb::of(bar, self.glide(terminal), track, least))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(offset: u64) -> Scrollbar {
        Scrollbar {
            total: 224,
            offset,
            len: 24,
        }
    }

    #[test]
    fn a_glide_moves_the_thumb_by_its_part_of_a_row() {
        let whole = Thumb::of(bar(100), 0.0, 400.0, 24.0);
        let half = Thumb::of(bar(100), 0.5, 400.0, 24.0);
        let row = Thumb::of(bar(101), 0.0, 400.0, 24.0);
        assert!(((half.top - whole.top) - (row.top - whole.top) / 2.0).abs() < 1e-4);
        assert!(row.top > whole.top, "toward the tail moves it down");
    }
}
