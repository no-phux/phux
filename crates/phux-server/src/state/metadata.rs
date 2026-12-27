use std::collections::{HashMap, HashSet};

use phux_protocol::ids::{GroupId, ResourceId as WireResourceId};
use phux_protocol::wire::frame::Scope;

use super::ServerState;
use super::client::ClientId;

/// Per-scope L3 metadata store and its subscription registry.
#[derive(Debug, Default)]
pub(crate) struct MetadataStore {
    /// Per-Terminal key → value, cleared when the Terminal closes.
    terminal: HashMap<WireResourceId, HashMap<String, Vec<u8>>>,
    /// Per-Group key → value.
    group: HashMap<GroupId, HashMap<String, Vec<u8>>>,
    /// Global key → value.
    global: HashMap<String, Vec<u8>>,
    /// Active `(scope, key)` subscriptions by client.
    subscriptions: HashMap<ClientId, HashSet<(Scope, String)>>,
    /// Bumped by every change to a key the workspace archive reads
    /// ([`is_archived_key`]); part of the autosave revision (ADR-0150).
    archived_revision: u64,
    /// Each pane's note rate limit, while it has spent any (`super::notes`).
    pub(super) note_gates: HashMap<WireResourceId, std::time::Instant>,
}

/// Whether `phux workspace save` reads `key`: a native agent-session
/// record (ADR-0068). Hot keys such as agent state stay out of the autosave
/// revision, and so do `<prefix>.layout/v1/<session>` keys: the archive
/// saves each session's arrangement, which `workspace_revision` hashes
/// directly.
fn is_archived_key(key: &str) -> bool {
    key == phux_protocol::wire::frame::RESOURCE_AGENT_SESSION_KEY
}

/// Outcome of a `SET_METADATA`; `Unchanged` suppresses the broadcast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MetadataSetOutcome {
    /// Key did not exist or held a different value; value was written.
    Changed,
    /// Key already held the identical value; no broadcast needed.
    Unchanged,
}

impl MetadataStore {
    /// Every Resource-scope value stored at `key`.
    pub(crate) fn resource_values<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a [u8]> {
        self.terminal
            .values()
            .filter_map(move |values| values.get(key).map(Vec::as_slice))
    }

    /// Get the value at `(scope, key)`, if any.
    #[must_use]
    pub fn get(&self, scope: &Scope, key: &str) -> Option<Vec<u8>> {
        match scope {
            Scope::Resource(tid) => self.terminal.get(tid).and_then(|m| m.get(key)).cloned(),
            Scope::Group(gid) => self.group.get(gid).and_then(|m| m.get(key)).cloned(),
            Scope::Global => self.global.get(key).cloned(),
            // Unknown forward-compat scope: no value.
            _ => None,
        }
    }

    /// Set `(scope, key)`; reports whether it changed.
    pub fn set(&mut self, scope: &Scope, key: &str, value: Vec<u8>) -> MetadataSetOutcome {
        let bucket: &mut HashMap<String, Vec<u8>> = match scope {
            Scope::Resource(tid) => self.terminal.entry(tid.clone()).or_default(),
            Scope::Group(gid) => self.group.entry(*gid).or_default(),
            Scope::Global => &mut self.global,
            // Unknown forward-compat scope: drop the write.
            _ => return MetadataSetOutcome::Unchanged,
        };
        if let Some(prev) = bucket.get(key)
            && prev == &value
        {
            return MetadataSetOutcome::Unchanged;
        }
        bucket.insert(key.to_owned(), value);
        self.note_archived_change(key);
        MetadataSetOutcome::Changed
    }

    /// Delete `(scope, key)`; reports whether it existed.
    pub fn delete(&mut self, scope: &Scope, key: &str) -> bool {
        let existed = self.remove(scope, key);
        if existed {
            self.note_archived_change(key);
        }
        existed
    }

    fn note_archived_change(&mut self, key: &str) {
        if is_archived_key(key) {
            self.archived_revision = self.archived_revision.wrapping_add(1);
        }
    }

    fn remove(&mut self, scope: &Scope, key: &str) -> bool {
        match scope {
            Scope::Resource(tid) => self
                .terminal
                .get_mut(tid)
                .and_then(|m| m.remove(key))
                .is_some(),
            Scope::Group(gid) => self
                .group
                .get_mut(gid)
                .and_then(|m| m.remove(key))
                .is_some(),
            Scope::Global => self.global.remove(key).is_some(),
            // Unknown forward-compat variant: nothing to delete.
            _ => false,
        }
    }

    /// List every key in `scope` (no values, sorted for determinism).
    #[must_use]
    pub fn list(&self, scope: &Scope) -> Vec<String> {
        let mut keys: Vec<String> = match scope {
            Scope::Resource(tid) => self
                .terminal
                .get(tid)
                .map_or_default(|m| m.keys().cloned().collect()),
            Scope::Group(gid) => self
                .group
                .get(gid)
                .map_or_default(|m| m.keys().cloned().collect()),
            Scope::Global => self.global.keys().cloned().collect(),
            // Unknown forward-compat variant: empty listing.
            _ => Vec::new(),
        };
        keys.sort();
        keys
    }

    /// Every client subscribed to `(scope, key)`, in no particular order.
    #[must_use]
    pub(crate) fn subscribers_for(&self, scope: &Scope, key: &str) -> Vec<ClientId> {
        let pair = (scope.clone(), key.to_owned());
        self.subscriptions
            .iter()
            .filter(|(_, held)| held.contains(&pair))
            .map(|(client, _)| *client)
            .collect()
    }
}

impl ServerState {
    /// Borrow the L3 metadata store.
    #[must_use]
    pub const fn metadata(&self) -> &MetadataStore {
        &self.metadata
    }

    /// Store `value` and broadcast `MetadataChanged` to L3-capable
    /// subscribers (`try_send`). Returns the targeted clients.
    pub(crate) fn metadata_set(
        &mut self,
        scope: &Scope,
        key: &str,
        value: Vec<u8>,
    ) -> Vec<ClientId> {
        self.metadata_set_by(scope, key, value, None)
    }

    /// [`Self::metadata_set`] attributed to `writer` (ADR-0123); `None` is
    /// the server.
    pub(crate) fn metadata_set_by(
        &mut self,
        scope: &Scope,
        key: &str,
        value: Vec<u8>,
        writer: Option<ClientId>,
    ) -> Vec<ClientId> {
        // A record named after its kind gets this server's unique name first,
        // so the dedup below compares what is actually stored.
        let value = match scope {
            Scope::Resource(pane) if key == phux_protocol::wire::frame::RESOURCE_AGENT_KEY => {
                let held = self.metadata.terminal.get(pane).and_then(|v| v.get(key));
                let others = self
                    .metadata
                    .terminal
                    .iter()
                    .filter(|(id, _)| *id != pane)
                    .filter_map(|(_, values)| values.get(key).map(Vec::as_slice));
                phux_agent_session::names::with_unique_name(value, held.map(Vec::as_slice), others)
            }
            _ => value,
        };
        // Equal bytes return early before any broadcast or write.
        let prev = self.metadata.get(scope, key);
        if prev.as_ref() == Some(&value) {
            return Vec::new();
        }
        let note_history = match scope {
            Scope::Resource(pane) if key == phux_protocol::wire::frame::RESOURCE_NOTE_KEY => {
                if !self.note_due(pane, std::time::Instant::now()) {
                    return Vec::new();
                }
                self.note_history_with(pane, &value)
            }
            _ => None,
        };
        if matches!(scope, Scope::Global) && key == phux_config::KeepAwake::MODE_KEY {
            crate::keep_awake::nudge();
        }
        // Every writer of the agent record (detector, program status, a
        // client's SET_METADATA, the satellite mirror) stores it here, so
        // this is where an absent phone hears that an agent finished.
        if let Scope::Resource(pane) = scope
            && key == phux_protocol::wire::frame::RESOURCE_AGENT_KEY
        {
            crate::push::on_agent_record(self, pane, prev.as_deref(), &value);
            self.mark_unseen_finish(pane, prev.as_deref(), &value);
            self.retract_hook_ask_on_record(pane, prev.as_deref(), Some(&value));
            // The pane remembers where this agent's output starts
            // (`phux snapshot --since-agent`).
            if phux_agent_session::agent_record::AgentRecordJson::starts_agent(
                prev.as_deref(),
                &value,
            ) && let Some(handle) = self
                .idspace
                .resource_from_wire(pane)
                .and_then(|id| self.resources().handle(id))
                && let Some(parent) = handle.companion::<phux_agent_session::parent::AgentParent>()
            {
                let _ = parent
                    .mailbox
                    .try_send(phux_agent_session::parent::AgentParentRequest::AgentStarted);
            }
        }
        let delivered = self.broadcast_metadata_change(scope, key, Some(&value), writer);
        let _ = self.metadata.set(scope, key, value);
        if let Some(history) = note_history {
            self.metadata_set(
                scope,
                phux_protocol::wire::frame::RESOURCE_NOTE_HISTORY_KEY,
                history,
            );
        }
        delivered
    }

    /// Delete and broadcast a tombstone; idempotent.
    pub(crate) fn metadata_delete(&mut self, scope: &Scope, key: &str) -> Vec<ClientId> {
        self.metadata_delete_by(scope, key, None)
    }

    /// [`Self::metadata_delete`] attributed to `writer` (ADR-0123).
    pub(crate) fn metadata_delete_by(
        &mut self,
        scope: &Scope,
        key: &str,
        writer: Option<ClientId>,
    ) -> Vec<ClientId> {
        if let Scope::Resource(pane) = scope
            && key == phux_protocol::wire::frame::RESOURCE_AGENT_KEY
        {
            let prev = self.metadata.get(scope, key);
            self.retract_hook_ask_on_record(pane, prev.as_deref(), None);
        }
        let existed = self.metadata.delete(scope, key);
        if !existed {
            return Vec::new();
        }
        self.broadcast_metadata_change(scope, key, None, writer)
    }

    /// The single fanout for set, delete, and broadcast-only: `None` is a
    /// tombstone; `writer` becomes the frame's `actor`.
    fn broadcast_metadata_change(
        &self,
        scope: &Scope,
        key: &str,
        value: Option<&[u8]>,
        writer: Option<ClientId>,
    ) -> Vec<ClientId> {
        let subscribers = self.metadata.subscribers_for(scope, key);
        let actor = writer.map(|client| self.clients.actor_ref(client));
        self.clients
            .broadcast_metadata_changed(&subscribers, scope, key, value, actor.as_ref())
    }
}

#[cfg(test)]
mod tests;
