//! The server's unseen marks (`phux.unseen/v1`) on the panes this client
//! knows, and the walk `next-unseen` takes through them
//! (`docs/scripting.md#unseen-marks`).

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::PaneUnseen;

/// Connection-lifetime: a session switch carries the marks and the walk
/// ([`Self::carry`]); the watches and view reports end with the attachment.
#[derive(Debug, Default)]
pub(in crate::attach) struct UnseenMarks {
    /// Marked panes, and when this client first heard each was marked.
    since: HashMap<ResourceId, Instant>,
    /// The marked pane `next-unseen` last landed on, and its mark's time:
    /// once the look clears the mark, the walk goes on from there.
    landed: Option<(ResourceId, Instant)>,
    /// Panes with a `GET` and `SUBSCRIBE` out.
    pub(in crate::attach) watched: HashSet<ResourceId>,
    /// In-flight `GET_METADATA` request id → its pane.
    pub(in crate::attach) reads: HashMap<u32, ResourceId>,
    /// The panes last reported in this client's view (`phux.in-view/v1`).
    pub(in crate::attach) in_view: HashSet<ResourceId>,
}

impl UnseenMarks {
    /// What a session switch hands the next attachment.
    pub(in crate::attach) fn carry(&mut self) -> Self {
        Self {
            since: std::mem::take(&mut self.since),
            landed: self.landed.take(),
            ..Self::default()
        }
    }

    /// Fold a read or change of `pane`'s mark; true when it changed.
    pub(in crate::attach) fn set(&mut self, pane: ResourceId, value: Option<&[u8]>) -> bool {
        self.set_at(pane, value, Instant::now())
    }

    fn set_at(&mut self, pane: ResourceId, value: Option<&[u8]>, now: Instant) -> bool {
        let marked = value
            .and_then(PaneUnseen::decode)
            .is_some_and(|mark| mark > PaneUnseen::Seen);
        if !marked {
            return self.since.remove(&pane).is_some();
        }
        // A stronger mark keeps the first one's time.
        let fresh = !self.since.contains_key(&pane);
        self.since.entry(pane).or_insert(now);
        fresh
    }

    /// Forget panes no longer in `live`.
    pub(in crate::attach) fn retain(&mut self, live: &[ResourceId]) {
        self.since.retain(|id, _| live.contains(id));
        self.watched.retain(|id| live.contains(id));
        self.reads.retain(|_, id| live.contains(id));
    }

    /// The pane after `focused` in the walk: `waiting` in its order, then
    /// the `reachable` marked panes oldest first, wrapping. `None` when
    /// there is neither.
    pub(in crate::attach) fn next(
        &mut self,
        waiting: &[ResourceId],
        focused: Option<&ResourceId>,
        reachable: impl Fn(&ResourceId) -> bool,
    ) -> Option<ResourceId> {
        let mut marked: Vec<(Instant, &ResourceId)> = (self.since.iter())
            .filter(|(id, _)| !waiting.contains(id) && reachable(id))
            .map(|(id, at)| (*at, id))
            .collect();
        marked.sort();
        let walk: Vec<&ResourceId> = waiting.iter().chain(marked.iter().map(|m| m.1)).collect();
        let after = match focused.and_then(|f| walk.iter().position(|id| *id == f)) {
            Some(at) => at + 1,
            // The look cleared the mark focus landed on: go on from its place.
            None => match (&self.landed, focused) {
                (Some((id, at)), Some(f)) if id == f => {
                    waiting.len() + marked.iter().filter(|m| m.0 <= *at).count()
                }
                _ => 0,
            },
        };
        let next = (*walk.get(after).or_else(|| walk.first())?).clone();
        self.landed = (!waiting.contains(&next))
            .then(|| self.since.get(&next).map(|at| (next.clone(), *at)))
            .flatten();
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn tid(id: u32) -> ResourceId {
        ResourceId::local(id)
    }

    /// One waiting pane, two finished panes nobody saw and one seen: the
    /// walk visits the waiting one, then the unseen ones oldest first, each
    /// mark clearing as it lands, then wraps; the seen pane and one it cannot
    /// reach never come up.
    #[test]
    fn the_walk_takes_waiting_then_unseen_oldest_first() {
        let t0 = Instant::now();
        let mut marks = UnseenMarks::default();
        assert!(marks.set_at(tid(3), Some(b"finished"), t0 + Duration::from_secs(2)));
        assert!(marks.set_at(tid(2), Some(b"finished"), t0 + Duration::from_secs(1)));
        assert!(!marks.set_at(tid(4), Some(b"seen"), t0));
        assert!(!marks.set_at(tid(2), Some(b"bell"), t0 + Duration::from_secs(5)));
        // Marked, but shown nowhere this client could go.
        marks.set_at(tid(5), Some(b"output"), t0);
        let waiting = [tid(1)];
        let focused = tid(9);

        let mut visited = Vec::new();
        let mut at = Some(&focused);
        let mut current;
        for _ in 0..4 {
            current = (marks.next(&waiting, at, |id| *id != tid(5))).expect("a pane to visit");
            // Landing shows the pane, and the server clears its mark.
            marks.set(current.clone(), Some(b"seen"));
            visited.push(current.clone());
            at = visited.last();
        }
        assert_eq!(visited, [tid(1), tid(2), tid(3), tid(1)]);
        assert_eq!(
            UnseenMarks::default().next(&[], Some(&focused), |_| true),
            None
        );
    }

    /// Focus moved by hand starts the walk over from the top; a switch
    /// carries the marks and the walk's place.
    #[test]
    fn the_walk_starts_over_from_a_pane_it_did_not_land_on() {
        let t0 = Instant::now();
        let mut marks = UnseenMarks::default();
        marks.set_at(tid(2), Some(b"output"), t0);
        marks.set_at(tid(3), Some(b"output"), t0 + Duration::from_secs(1));
        let waiting = [tid(1)];
        assert_eq!(marks.next(&waiting, Some(&tid(1)), |_| true), Some(tid(2)));
        marks.set(tid(2), Some(b"seen"));
        assert_eq!(marks.next(&waiting, Some(&tid(8)), |_| true), Some(tid(1)));

        assert_eq!(marks.next(&waiting, Some(&tid(1)), |_| true), Some(tid(3)));
        let mut carried = marks.carry();
        carried.set(tid(3), Some(b"seen"));
        assert_eq!(
            carried.next(&waiting, Some(&tid(3)), |_| true),
            Some(tid(1))
        );
        assert!(marks.since.is_empty() && marks.landed.is_none());
    }
}
