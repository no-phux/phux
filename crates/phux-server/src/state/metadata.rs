use std::collections::{HashMap, HashSet};

use phux_protocol::ids::{GroupId, ResourceId as WireResourceId};
use phux_protocol::wire::frame::Scope;
use tokio::sync::mpsc;

use super::ServerState;
use super::client::ClientId;
use crate::mailbox::Outbound;

/// Most metadata subscriptions one connection may hold. There is no reply
/// or unsubscribe verb, so this bounds a long-lived connection. A client
/// watches every pane it lists: the TUI holds five keys per pane of its own
/// session (agent, occupant, note, notify, unseen) and three per pane of a
/// peer session, rune seven or eight per pane, each plus a few global keys.
/// At eight per pane this covers 2,048 live panes, past the 1,366 one
/// session can attach (`MAX_AGGREGATE_BOOTSTRAP_PANES`).
const MAX_SUBSCRIPTIONS_PER_CLIENT: usize = 8 * 2_048;

/// Per-scope L3 metadata store and its subscription registry.
#[derive(Debug, Default)]
pub struct MetadataStore {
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
pub enum MetadataSetOutcome {
    /// Key did not exist or held a different value; value was written.
    Changed,
    /// Key already held the identical value; no broadcast needed.
    Unchanged,
}

/// Outcome of [`super::ServerState::rename_session`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameOutcome {
    /// Renamed (or already so named): `COMMAND_RESULT { Ok }`.
    Renamed,
    /// No session matched the current name; reply `SESSION_NOT_FOUND`.
    NotFound,
    /// The name is taken: `INVALID_COMMAND`.
    NameTaken,
}

/// Outcome of [`super::ServerState::set_session_keep_empty`], the legacy
/// keep-empty mark translated into a session lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeepEmptyOutcome {
    /// The session's mark flipped to the requested value; the session stays.
    Changed,
    /// The session already carried the requested mark; nothing changed.
    Unchanged,
    /// Cleared on an empty session, which was therefore removed.
    Removed,
    /// No session matched the name.
    NotFound,
}

/// Keys the server intercepts on write (the payload is a command, not a
/// stored value); the only keys `metadata_broadcast` accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServerInterceptedKey {
    /// `phux.session.name/v1` — rename payload `current\0new`.
    SessionName,
    /// `phux.session.keep_empty/v1` — mark payload `name\0true|false`.
    SessionKeepEmpty,
}

impl ServerInterceptedKey {
    /// The conventional key string this variant broadcasts on.
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::SessionName => phux_protocol::wire::frame::SESSION_NAME_KEY,
            Self::SessionKeepEmpty => phux_protocol::wire::frame::SESSION_KEEP_EMPTY_KEY,
        }
    }
}

impl MetadataStore {
    /// The Group- and Global-scope entries a graceful upgrade carries.
    /// Terminal-scope values are left for their writers to republish, but for
    /// the few that have none ([`super::ServerState::carried_pane_metadata`]).
    pub(crate) fn upgrade_entries(&self) -> impl Iterator<Item = (Option<GroupId>, &str, &[u8])> {
        let group = self.group.iter().flat_map(|(gid, values)| {
            values
                .iter()
                .map(|(key, value)| (Some(*gid), key.as_str(), value.as_slice()))
        });
        let global = self
            .global
            .iter()
            .map(|(key, value)| (None, key.as_str(), value.as_slice()));
        group.chain(global)
    }

    /// Every local pane's value stored at `key`, by wire id, for an upgrade.
    pub(crate) fn local_entries<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Iterator<Item = (u32, &'a [u8])> {
        self.terminal
            .iter()
            .filter_map(move |(id, values)| Some((id.local_id()?, values.get(key)?.as_slice())))
    }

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

    /// Presence without cloning a potentially large metadata value.
    #[must_use]
    pub(crate) fn contains(&self, scope: &Scope, key: &str) -> bool {
        match scope {
            Scope::Resource(id) => self
                .terminal
                .get(id)
                .is_some_and(|values| values.contains_key(key)),
            Scope::Group(id) => self
                .group
                .get(id)
                .is_some_and(|values| values.contains_key(key)),
            Scope::Global => self.global.contains_key(key),
            _ => false,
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

    /// How many times a key the workspace archive reads (an agent-session
    /// record) has changed.
    #[must_use]
    pub(crate) const fn archived_revision(&self) -> u64 {
        self.archived_revision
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

    /// Drop `terminal`'s keys and every subscription naming it, so a
    /// long-lived watcher does not accumulate dead subscriptions.
    pub(crate) fn forget_resource(&mut self, terminal: &WireResourceId) {
        self.terminal.remove(terminal);
        for held in self.subscriptions.values_mut() {
            held.retain(|(scope, _)| !matches!(scope, Scope::Resource(tid) if tid == terminal));
        }
    }

    /// Register a subscription under `MAX_SUBSCRIPTIONS_PER_CLIENT`. `true`
    /// if active (re-subscribing is idempotent); `false` if the client is at
    /// the cap. The caller can only log a refusal (no reply frame).
    pub fn subscribe(&mut self, client: ClientId, scope: Scope, key: String) -> bool {
        let held = self.subscriptions.entry(client).or_default();
        let pair = (scope, key);
        if held.contains(&pair) {
            return true;
        }
        if held.len() >= MAX_SUBSCRIPTIONS_PER_CLIENT {
            return false;
        }
        held.insert(pair);
        true
    }

    /// How many subscriptions `client` holds.
    #[must_use]
    pub(crate) fn subscriptions_held(&self, client: ClientId) -> usize {
        self.subscriptions.get(&client).map_or(0, HashSet::len)
    }

    /// Drop every subscription owned by `client`. Called on detach.
    pub(crate) fn drop_client(&mut self, client: ClientId) {
        self.subscriptions.remove(&client);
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
    pub fn metadata_set(&mut self, scope: &Scope, key: &str, value: Vec<u8>) -> Vec<ClientId> {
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

    /// Drop a Terminal's keys and subscriptions (the satellite mirror, after
    /// tombstoning, ADR-0136).
    pub(crate) fn drop_terminal_metadata(&mut self, terminal: &WireResourceId) {
        self.metadata.forget_resource(terminal);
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

    /// Broadcast `value` for an intercepted key without storing it: the
    /// payload is a command, and storing it would leak into reads and let
    /// dedup swallow a legitimate repeat. Callers broadcast only when the
    /// mutation happened. Returns the targeted clients.
    #[must_use]
    pub(crate) fn metadata_broadcast(
        &self,
        scope: &Scope,
        key: ServerInterceptedKey,
        value: &[u8],
    ) -> Vec<ClientId> {
        self.metadata_broadcast_by(scope, key, value, None)
    }

    /// [`Self::metadata_broadcast`] attributed to `writer` (ADR-0123).
    #[must_use]
    pub(crate) fn metadata_broadcast_by(
        &self,
        scope: &Scope,
        key: ServerInterceptedKey,
        value: &[u8],
        writer: Option<ClientId>,
    ) -> Vec<ClientId> {
        self.broadcast_metadata_change(scope, key.as_str(), Some(value), writer)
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

    /// Track a one-shot session-create result key (already written); at
    /// most 256 unread per connection, oldest evicted.
    pub(crate) fn track_session_create_result(&mut self, client_id: ClientId, key: String) {
        const MAX_PENDING_PER_CLIENT: usize = 256;
        // Scope the borrow so `metadata_delete` can take `&mut self`.
        let evicted = {
            let keys = self
                .clients
                .session_create_results
                .entry(client_id)
                .or_default();
            let evicted = (keys.len() >= MAX_PENDING_PER_CLIENT)
                .then(|| keys.pop_front())
                .flatten();
            keys.push_back(key);
            evicted
        };
        if let Some(key) = evicted {
            let _ = self.metadata_delete(&phux_protocol::wire::frame::Scope::Global, &key);
        }
    }

    /// Consume a one-shot session-create result and forget its owner.
    pub(crate) fn consume_session_create_result(&mut self, key: &str) {
        let _ = self.metadata_delete(&phux_protocol::wire::frame::Scope::Global, key);
        self.disown_session_create_result(key);
    }

    /// Forget every owner of the result at `key`, keeping the value (a
    /// replayed create hands it back, ADR-0126).
    pub(crate) fn disown_session_create_result(&mut self, key: &str) {
        for keys in self.clients.session_create_results.values_mut() {
            keys.retain(|candidate| candidate != key);
        }
        self.clients
            .session_create_results
            .retain(|_, keys| !keys.is_empty());
    }

    /// Subscribe `client_id` (already checked L3-capable), remembering `tx`
    /// for headless consumers. `false` at the per-connection cap, in which
    /// case the mailbox is not remembered either.
    pub(crate) fn metadata_subscribe(
        &mut self,
        client_id: ClientId,
        scope: Scope,
        key: String,
        tx: mpsc::Sender<Outbound>,
    ) -> bool {
        let accepted = self.metadata.subscribe(client_id, scope, key);
        if accepted {
            self.clients.remember_metadata_mailbox(client_id, tx);
        }
        accepted
    }
}

#[cfg(test)]
mod tests;
