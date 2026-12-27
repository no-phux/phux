//! The server-wide event journal (ADR-0123, `docs/protocol.md#receipts-retries-and-backpressure`).
//!
//! Every event is stamped here once with a server-wide `seq` and kept in a
//! ring bounded by count and estimated size, oldest evicted first. A restart
//! empties it (visible through `HELLO_OK.server_id`). Delivery is
//! [`super::events`]'s job.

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
