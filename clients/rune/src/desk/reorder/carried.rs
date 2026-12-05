//! A row the server's news carries past its neighbours (another window
//! reordered the tabs, or the sessions) passes over them as a dropped row
//! does, on the sidebar's ground, rather than through them, text on text.

use std::hash::{Hash, Hasher};
use std::time::Duration;

use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::lift::LANDING;
use crate::desk::Desk;

impl Desk {
    /// Note the sidebar's order after news arrived; when it moved a row
    /// past others, carry the one that moved furthest over them.
    pub(crate) fn note_row_order(&mut self) {
        let order = crate::ui::sidebar_drawn(self).order;
        let mut frame = std::hash::DefaultHasher::new();
        (&self.connection.view_server, &self.views.spec).hash(&mut frame);
        let frame = frame.finish();
        let reorder = &mut self.connection.reorder;
        let before = std::mem::replace(&mut reorder.seen, order);
        let same = std::mem::replace(&mut reorder.seen_in, frame) == frame;
        if let Some(row) = furthest(&before, &reorder.seen).filter(|_| same) {
            reorder.carried = Some((row, self.clock));
        }
    }

    /// A carried or dropped row rides over its neighbours for `LANDING`:
    /// wake when that ends, and draw once more after, so it lowers into
    /// the list rather than staying raised until something else draws.
    /// True when one ended this poll.
    pub(crate) fn settle_landings(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let reorder = &mut self.connection.reorder;
        let ended = |at: f64| clock - at >= LANDING;
        let carried = reorder.carried.take_if(|(_, at)| ended(*at)).is_some();
        let landed = reorder.landed.take_if(|(_, at)| ended(*at)).is_some();
        let ats = [
            reorder.carried.as_ref().map(|c| c.1),
            reorder.landed.map(|l| l.1),
        ];
        if let Some(at) = ats.into_iter().flatten().reduce(f64::min) {
            tx.wake_after(Duration::from_secs_f64((at + LANDING - clock).max(0.0)));
        }
        carried || landed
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

    /// Scene's desk with its row order noted, then that order reversed as
    /// if the rows had been the other way round before the news.
    fn reversed() -> crate::desk::Desk {
        let scene = crate::test_support::scene::Scene::new(str::to_owned, false);
        let mut desk = scene.desk;
        crate::test_support::scene::Scene::arrive(scene.topology, scene.agents)(
            &mut desk,
            &mut rune::Tx::default(),
        );
        desk.note_row_order();
        assert!(
            desk.connection.reorder.seen.len() > 1,
            "the scene lists rows"
        );
        desk.connection.reorder.seen.reverse();
        desk
    }

    #[test]
    fn news_reordering_the_rows_carries_one() {
        let mut desk = reversed();
        desk.note_row_order();
        assert!(desk.connection.reorder.carried.is_some());
    }

    /// The person changed the view: a later arrival finds the rows in
    /// another order, which no news moved, and carries none over the rest.
    #[test]
    fn a_new_view_carries_nothing() {
        let mut desk = reversed();
        desk.views.spec.merge_single = !desk.views.spec.merge_single;
        desk.note_row_order();
        assert_eq!(desk.connection.reorder.carried, None);
    }

    /// The landing ends on its own: the row lowers into the list once
    /// its time is up, whether or not anything else draws.
    #[test]
    fn a_carried_row_lands_when_its_time_is_up() {
        let mut desk = reversed();
        desk.note_row_order();
        let row = desk.connection.reorder.carried.clone().expect("carried").0;
        let mut tx = rune::Tx::default();
        assert!(!desk.settle_landings(&mut tx), "still landing");
        assert!(desk.carried(&row));
        desk.set_clock(desk.clock + super::LANDING);
        assert!(desk.settle_landings(&mut tx), "its landing ended: draw");
        assert!(!desk.carried(&row));
        assert_eq!(desk.connection.reorder.carried, None);
        assert!(!desk.settle_landings(&mut tx), "and only once");
    }

    #[test]
    fn rows_coming_and_going_carry_nothing() {
        assert_eq!(furthest(&ids(&[1, 2, 3]), &ids(&[1, 3])), None);
        assert_eq!(furthest(&ids(&[1, 3]), &ids(&[1, 2, 3])), None);
        assert_eq!(furthest(&[], &ids(&[1, 2])), None);
    }
}
