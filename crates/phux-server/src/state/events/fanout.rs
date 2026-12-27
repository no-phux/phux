//! The [`ServerState`] side: recording, subscribing, the pump, and the
//! one fan-out path.

use crate::state::ServerState;

impl ServerState {
    /// [`Self::record_relayed_event_as`] with no known consumer.
    #[cfg(test)]
    pub(crate) fn record_relayed_event(
        &mut self,
        terminal: WireResourceId,
        event: AgentEvent,
        satellite: Option<&EventStamp>,
    ) -> Option<u64> {
        self.record_relayed_event_as(terminal, event, satellite, None)
    }

    /// Re-bound the journal (entries and bytes) after construction.
    #[cfg(test)]
    pub(crate) fn set_event_journal_bounds(&mut self, entries: usize, bytes: usize) {
        self.journal.set_bounds(entries, bytes);
    }
}
