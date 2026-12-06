//! Topology continuity observed at canonical cache folds, not frontend polls.

use super::{
    ArrangementKey, ArrangementValue, EntryBinding, HandleDoc, HashSet, OrganizationReplica,
    Revision, SessionKey, TopologySnapshot,
};

impl OrganizationReplica {
    /// Read canonical handle-space data and per-fold topology evidence together.
    ///
    /// Call inside the same `Client::with_control`
    /// closure used to capture connection/route ownership; tokens grant no
    /// authority and do not replace those fences. The legacy accessor remains
    /// canonical and unchanged. Missing evidence returns an empty fail-closed
    /// snapshot, not missing canonical data. No evidence enters shared writes.
    #[must_use]
    pub fn arrangement_document_observed(
        &self,
        session: &SessionKey,
    ) -> Option<(
        ArrangementKey,
        Revision,
        HandleDoc,
        EntryBinding,
        TopologySnapshot,
    )> {
        let (key, revision, doc, binding) = self.arrangement_document(session)?;
        let observation = self
            .topology_snapshots
            .get(&key)
            .cloned()
            .unwrap_or_default();
        Some((key, revision, doc, binding, observation))
    }

    pub(super) fn cache_arrangement(&mut self, value: ArrangementValue) {
        let previous = self.topology_snapshots.get(&value.key).filter(|_| {
            self.arrangements
                .get(&value.key)
                .is_some_and(|old| old.owner == value.owner)
        });
        let snapshot = self.topology_clock.observe(previous, &value.document);
        self.topology_snapshots.insert(value.key, snapshot);
        self.arrangements.insert(value.key, value);
    }

    pub(super) fn remove_arrangement(&mut self, key: &ArrangementKey) {
        self.arrangements.remove(key);
        self.topology_snapshots.remove(key);
    }

    pub(super) fn retain_arrangements(&mut self, known: &HashSet<ArrangementKey>) {
        self.arrangements.retain(|key, _| known.contains(key));
        self.topology_snapshots.retain(|key, _| known.contains(key));
    }

    pub(super) fn set_session_arrangement(&mut self, owner: SessionKey, key: ArrangementKey) {
        let previous = self
            .sessions
            .iter_mut()
            .find(|session| session.key == owner)
            .and_then(|session| session.arrangement.replace(key));
        self.retire_superseded_arrangement(previous);
    }

    // Only an explicitly superseded known reference may be retired here.
    // Absent owners can still be buffered in an incomplete seed, and public
    // arrangement fetches do not require the owner to be inventoried at all.
    pub(super) fn retire_superseded_arrangement(&mut self, previous: Option<ArrangementKey>) {
        let Some(key) = previous else {
            return;
        };
        if !self
            .sessions
            .iter()
            .any(|session| session.arrangement == Some(key))
        {
            self.remove_arrangement(&key);
        }
    }
}

#[cfg(test)]
mod tests;
