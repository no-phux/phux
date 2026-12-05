//! Topology continuity observed at canonical cache folds, not frontend polls.

use super::{
    ArrangementKey, ArrangementOwner, ArrangementValue, EntryBinding, HandleDoc, HashSet,
    OrganizationReplica, Revision, SessionKey, TopologySnapshot,
};

impl OrganizationReplica {
    /// Read canonical handle-space data and per-fold topology evidence together.
    ///
    /// Call inside the same `Client::with_control`
    /// closure used to capture connection/route ownership; tokens grant no
    /// authority and do not replace those fences. The legacy accessor remains
    /// canonical and unchanged. No evidence enters the stored/written document.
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
        let observation = self.topology_snapshots.get(&key)?.clone();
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
        if let Some(session) = self
            .sessions
            .iter_mut()
            .find(|session| session.key == owner)
        {
            session.arrangement = Some(key);
        }
        self.retire_unreferenced_arrangements();
    }

    pub(super) fn retire_unreferenced_arrangements(&mut self) {
        let known = self
            .arrangements
            .iter()
            .filter(|(key, value)| match value.owner {
                ArrangementOwner::Session(_) => self
                    .sessions
                    .iter()
                    .any(|s| s.arrangement.as_ref() == Some(*key)),
                _ => true,
            })
            .map(|(key, _)| *key)
            .collect();
        self.retain_arrangements(&known);
    }
}

#[cfg(test)]
mod tests;
