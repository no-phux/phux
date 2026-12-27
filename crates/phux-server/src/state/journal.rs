//! The server-wide event journal (ADR-0123, `docs/protocol.md#receipts-retries-and-backpressure`).
//!
//! Every event is stamped here once with a server-wide `seq` and kept in a
//! ring bounded by count and estimated size, oldest evicted first. A restart
//! empties it (visible through `HELLO_OK.server_id`). Delivery is
//! [`super::events`]'s job.

use crate::policy::filter::EventSubject;
use std::collections::VecDeque;

use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::wire::frame::{AgentEvent, EventStamp};

/// One stamped event, kept decoded because older subscribers see some
/// values rendered differently.
#[derive(Debug, Clone)]
pub(crate) struct JournalEntry {
    /// The resource the event concerns.
    pub(crate) terminal: Option<WireResourceId>,
    /// The widened audience, as [`EventRecord::parent`].
    pub(crate) parent: Option<WireResourceId>,
    pub(crate) event: AgentEvent,
    /// The stamp every subscriber sees.
    pub(crate) stamp: EventStamp,
    /// Estimated encoded size, charged against the byte bound.
    bytes: usize,
    /// Relayed from a satellite: stamped here but not retained.
    relayed: bool,
    /// Where the event sat when recorded, as [`EventRecord::subject`].
    pub(crate) subject: EventSubject,
}

/// The bounded ring of stamped events.
#[derive(Debug)]
pub(crate) struct Journal {
    entries: VecDeque<JournalEntry>,
    /// The last `seq` assigned; `0` before the first.
    head: u64,
    /// The newest `seq` evicted from the ring; `0` while nothing has been.
    /// A cursor below it cannot be replayed in full.
    evicted_through: u64,
    /// Sum of the retained entries' estimated sizes.
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl Journal {
    /// An empty journal bounded by `max_entries` events and `max_bytes`
    /// estimated encoded bytes.
    #[must_use]
    pub(crate) const fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            head: 0,
            evicted_through: 0,
            bytes: 0,
            max_entries,
            max_bytes,
        }
    }

    /// Re-bound the ring, evicting whatever the new bounds no longer hold.
    #[cfg(test)]
    pub(crate) fn set_bounds(&mut self, max_entries: usize, max_bytes: usize) {
        self.max_entries = max_entries;
        self.max_bytes = max_bytes;
        self.evict_to_bounds();
    }

    /// Every retained entry, oldest first.
    #[cfg(test)]
    pub(crate) fn retained(&self) -> impl Iterator<Item = &JournalEntry> {
        self.entries.iter()
    }
}

pub(crate) use phux_resource::now_unix_ms;

#[cfg(test)]
mod tests {
    use super::*;

    fn bell(terminal: u32) -> EventRecord {
        EventRecord::new(Some(WireResourceId::local(terminal)), AgentEvent::Bell)
    }

    /// Everything a pull replay from `after` yields: its last gap and the
    /// admitted `seq`s.
    fn pull(
        journal: &Journal,
        after: u64,
        admits: impl Fn(&JournalEntry) -> bool,
    ) -> (Option<(u64, u64)>, Vec<u64>) {
        let (mut cursor, mut gap, mut seqs) = (after, None, Vec::new());
        loop {
            match journal.next_after(cursor, &admits) {
                NextEntry::Gap(first, last) => (gap, cursor) = (Some((first, last)), last),
                NextEntry::Entry(entry) => {
                    cursor = entry.seq();
                    seqs.push(cursor);
                }
                NextEntry::CaughtUp => return (gap, seqs),
            }
        }
    }

    #[test]
    fn the_no_replay_sentinel_is_never_assigned() {
        let mut journal = Journal::new(16, 1 << 20);
        journal.head = u64::MAX - 2;
        assert_eq!(journal.allocate_seq(), Some(u64::MAX - 1));
        assert_eq!(journal.allocate_seq(), None, "2^64 - 1 is never a seq");
        assert!(journal.record(bell(1), None, 0).is_none());
    }

    /// An unretained scope owes a cursor everything after it; the head and
    /// the sentinel are owed nothing, and a cursor ahead of the head is void.
    #[test]
    fn gaps_without_replay_name_what_the_cursor_missed() {
        let mut journal = Journal::new(16, 1 << 20);
        assert_eq!(
            journal.gap_without_replay(9),
            Some((1, 0)),
            "the empty range"
        );
        let _ = journal.record(bell(1), None, 0);
        let _ = journal.record(bell(1), None, 0);
        assert_eq!(journal.gap_without_replay(0), Some((1, 2)));
        assert_eq!(journal.gap_without_replay(2), None);
        assert_eq!(journal.gap_without_replay(u64::MAX), None);
        assert_eq!(journal.gap_without_replay(9), Some((1, 2)));
    }

    #[test]
    fn eviction_by_bytes_drops_whole_entries_oldest_first() {
        let long = |n: usize| {
            EventRecord::new(
                Some(WireResourceId::local(1)),
                AgentEvent::TitleChanged {
                    title: "x".repeat(n),
                },
            )
        };
        let mut journal = Journal::new(1024, 400);
        for _ in 0..3 {
            let _ = journal.record(long(100), None, 0);
        }
        assert!(journal.bytes <= 400);
        assert_eq!(pull(&journal, 0, |_| true), (Some((1, 1)), vec![2, 3]));
    }

    #[test]
    fn allocated_but_unretained_seqs_are_not_reported_as_gaps() {
        let mut journal = Journal::new(16, 1 << 20);
        let _ = journal.record(bell(1), None, 0);
        let _ = journal.allocate_seq();
        let _ = journal.record(bell(1), None, 0);
        assert_eq!(pull(&journal, 0, |_| true), (None, vec![1, 3]));
    }
}
