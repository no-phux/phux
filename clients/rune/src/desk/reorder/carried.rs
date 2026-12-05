//! A row the server's news carries past its neighbours (another window
//! reordered the tabs, or the sessions) passes over them as a dropped row
//! does, on the sidebar's ground, rather than through them, text on text.

use phux_protocol::ids::ResourceId;

use super::lift::LANDING;
use crate::desk::Desk;

impl Desk {
    /// Note the sidebar's order after news arrived; when it moved a row
    /// past others, carry the one that moved furthest over them.
    pub(crate) fn note_row_order(&mut self) {
        let order = crate::ui::sidebar_drawn(self).order;
        let before = std::mem::replace(&mut self.connection.reorder.seen, order);
        if let Some(row) = furthest(&before, &self.connection.reorder.seen) {
            self.connection.reorder.carried = Some((row, self.clock));
        }
    }

    /// Whether the sidebar's row `id` is being carried past its
    /// neighbours by the server's news.
    pub(crate) fn carried(&self, id: &ResourceId) -> bool {
        (self.connection.reorder.carried.as_ref())
            .is_some_and(|(row, at)| row == id && self.clock - at < LANDING)
    }
}

/// The row of both `before` and `after` whose place among the rows they
/// share moved most, up before down; none when their order held.
fn furthest(before: &[ResourceId], after: &[ResourceId]) -> Option<ResourceId> {
    let was: Vec<&ResourceId> = before.iter().filter(|id| after.contains(id)).collect();
    let now = after.iter().filter(|id| before.contains(id));
    now.enumerate()
        .filter_map(|(at, id)| {
            let from = was.iter().position(|old| *old == id)?;
            (from != at).then(|| (from.abs_diff(at), from > at, id.clone()))
        })
        .max_by_key(|(by, up, _)| (*by, *up))
        .map(|(.., id)| id)
}

#[cfg(test)]
mod tests {
    use super::furthest;
    use phux_protocol::ids::ResourceId;

    fn ids(ns: &[u32]) -> Vec<ResourceId> {
        ns.iter().copied().map(ResourceId::local).collect()
    }

    #[test]
    fn the_row_that_moved_furthest_is_carried() {
        let three = Some(ResourceId::local(3));
        assert_eq!(furthest(&ids(&[1, 2, 3]), &ids(&[3, 1, 2])), three);
        let two = Some(ResourceId::local(2));
        assert_eq!(furthest(&ids(&[1, 2, 3]), &ids(&[2, 1, 3])), two);
    }

    #[test]
    fn rows_coming_and_going_carry_nothing() {
        assert_eq!(furthest(&ids(&[1, 2, 3]), &ids(&[1, 3])), None);
        assert_eq!(furthest(&ids(&[1, 3]), &ids(&[1, 2, 3])), None);
        assert_eq!(furthest(&[], &ids(&[1, 2])), None);
    }
}
