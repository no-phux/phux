//! The server's wire-id space (ADR-0016): the sessions, terminals, and
//! legacy-window bridges between `phux-core` handles and `phux-protocol`
//! `u32` ids, held here because those crates must not depend on each other.
//!
//! Windows are gone from the model; the window bridge interns the one
//! synthetic window a legacy `GET_STATE` reports per non-empty session
//! (R06), keyed by that session, so its id is stable across calls and
//! upgrades.
//!
//! All three are an [`IdBridge`] with one exhaustion rule: fail fast rather
//! than alias (see [`crate::id_bridge`]), so ids run `1..=u32::MAX - 1`.
//! Only `ResourceId::Local` is minted; satellite terminals never enter
//! these tables, so [`Self::resource_from_wire`] returns `None` for them.

use phux_core::ids::{ResourceId, SessionId};
use phux_protocol::ids::{
    ResourceId as WireResourceId, SessionId as WireSessionId, WindowId as WireWindowId,
};

use crate::id_bridge::IdBridge;

/// The highest number a store is believed on. Nobody makes that many panes, so
/// a higher one is damage, and to go on from it would run out of numbers.
const BELIEVED: u32 = u32::MAX / 2;

/// Every core-id ↔ wire-id mapping and the monotonic allocators. Wire ids
/// start at 1 and are never reused.
#[derive(Debug)]
pub struct IdSpace {
    /// Session bridge.
    sessions: IdBridge<SessionId, WireSessionId>,
    /// Terminal bridge; its reverse map is the existence check for every
    /// Terminal-scoped command.
    terminals: IdBridge<ResourceId, WireResourceId>,
    /// Legacy window bridge: one synthetic window per session.
    windows: IdBridge<SessionId, WireWindowId>,
    /// The terminal id space's instance token (ADR-0109), minted with the
    /// allocator; an upgrade restores both.
    instance: phux_protocol::ids::ServerInstance,
    /// Pane ids a start set aside for the panes that last had them,
    /// taken by each pane's first intern ([`Self::reserve_terminals`]).
    reserved: std::collections::HashMap<ResourceId, u32>,
    /// Handles of stopped panes whose organization records survived reaping.
    finished: std::collections::HashMap<ResourceId, WireResourceId>,
}

/// Mint a random instance token from the OS CSPRNG.
#[allow(
    clippy::expect_used,
    reason = "a server cannot safely hand out ids without a token that names their space"
)]
fn fresh_instance() -> phux_protocol::ids::ServerInstance {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("OS CSPRNG unavailable for the instance token");
    phux_protocol::ids::ServerInstance::new(bytes)
}

impl Default for IdSpace {
    fn default() -> Self {
        Self::new()
    }
}

impl IdSpace {
    /// An empty id space with a fresh instance token.
    #[must_use]
    pub fn new() -> Self {
        Self {
            sessions: IdBridge::new(),
            terminals: IdBridge::new(),
            windows: IdBridge::new(),
            instance: fresh_instance(),
            reserved: std::collections::HashMap::new(),
            finished: std::collections::HashMap::new(),
        }
    }

    // -- instance token (ADR-0109) -------------------------------------

    /// The instance token naming this id space.
    #[must_use]
    pub const fn instance(&self) -> phux_protocol::ids::ServerInstance {
        self.instance
    }

    /// Adopt `instance` after an upgrade restored its allocators.
    pub(super) const fn set_instance(&mut self, instance: phux_protocol::ids::ServerInstance) {
        self.instance = instance;
    }

    // -- sessions -----------------------------------------------------

    /// Wire session id for `core`, allocating if needed.
    pub(crate) fn intern_session(&mut self, core: SessionId) -> WireSessionId {
        self.sessions.intern(core)
    }

    /// Forward lookup without allocating.
    #[must_use]
    pub(crate) fn session_wire(&self, core: SessionId) -> Option<WireSessionId> {
        self.sessions.wire(core).copied()
    }

    /// Reverse lookup: which core session (if any) does `wire` name?
    #[must_use]
    pub(crate) fn resolve_session(&self, wire: WireSessionId) -> Option<SessionId> {
        self.sessions.resolve(&wire)
    }

    /// Bind a session mapping from an upgrade blob (ADR-0032).
    pub fn bind_session(&mut self, core: SessionId, wire: WireSessionId) {
        self.sessions.bind(core, wire);
    }

    /// Drop `core`'s session mapping and its synthetic window's (neither id
    /// is reused).
    pub(crate) fn forget_session(&mut self, core: SessionId) {
        let _ = self.sessions.forget(core);
        let _ = self.windows.forget(core);
    }

    /// The next session wire id this space would allocate.
    #[must_use]
    pub(crate) const fn next_session_wire(&self) -> u32 {
        self.sessions.next_wire()
    }

    /// Restore the session allocator after a graceful upgrade.
    pub(crate) const fn set_next_session_wire(&mut self, next: u32) {
        self.sessions.set_next(next);
    }

    // -- terminals ----------------------------------------------------

    /// Wire terminal id, allocating if needed; idempotent (callers rely on
    /// re-interning).
    pub(crate) fn intern_resource(&mut self, terminal: ResourceId) -> WireResourceId {
        self.finished.remove(&terminal);
        if self.terminals.wire(terminal).is_none()
            && let Some(raw) = self.reserved.remove(&terminal)
        {
            let wire = WireResourceId::local(raw);
            if self.terminals.resolve(&wire).is_none() {
                self.terminals.bind(terminal, wire.clone());
                return wire;
            }
        }
        self.terminals.intern(terminal)
    }

    /// Set each pane's saved id aside for its next launch, before anything
    /// else allocates: fresh ids then start past all of them, so none is
    /// handed to another pane first. Only for panes without a bound id; a
    /// duplicate or out-of-range id is dropped.
    pub(crate) fn reserve_terminals(&mut self, saved: impl IntoIterator<Item = (ResourceId, u32)>) {
        let mut taken = std::collections::HashSet::new();
        for (terminal, raw) in saved {
            if raw == 0 || raw > BELIEVED || !taken.insert(raw) {
                continue;
            }
            if raw >= self.terminals.next_wire() {
                self.terminals.set_next(raw + 1);
            }
            self.reserved.insert(terminal, raw);
        }
    }

    /// Start after the ids an earlier run may have given out.
    pub(crate) fn skip_to(&mut self, first: crate::org_store::FirstFree) {
        let later = |stored: u32, now: u32| {
            if stored > BELIEVED {
                tracing::warn!(stored, "the store's next number is damaged; ignored");
                return now;
            }
            stored.max(now)
        };
        self.terminals
            .set_next(later(first.pane, self.terminals.next_wire()));
        self.sessions
            .set_next(later(first.session, self.sessions.next_wire()));
    }

    /// Whether `terminal`'s next launch takes a fresh id.
    pub(crate) fn takes_fresh_id(&self, terminal: ResourceId) -> bool {
        self.terminals.wire(terminal).is_none() && !self.reserved.contains_key(&terminal)
    }

    /// Reverse lookup; `None` for satellite ids by design.
    #[must_use]
    pub(crate) fn resource_from_wire(&self, wire: &WireResourceId) -> Option<ResourceId> {
        self.terminals.resolve(wire)
    }

    /// Forward lookup without allocating.
    #[must_use]
    pub(crate) fn resource_wire(&self, terminal: ResourceId) -> Option<&WireResourceId> {
        self.terminals.wire(terminal)
    }

    /// Bind a terminal mapping from an upgrade blob so the later intern is a
    /// no-op.
    pub(super) fn bind_resource(&mut self, terminal: ResourceId, wire: WireResourceId) {
        self.terminals.bind(terminal, wire);
    }

    /// Drop `terminal`'s mapping and return the retired wire id (the
    /// metadata scope and arbiter are keyed by it). Not reused.
    pub(super) fn retire_terminal(&mut self, terminal: ResourceId) -> Option<WireResourceId> {
        self.finished.remove(&terminal);
        self.terminals.forget(terminal)
    }

    /// Keep the old handle for organization lookups after its live route was removed.
    pub(super) fn remember_finished(&mut self, terminal: ResourceId, wire: WireResourceId) {
        self.finished.insert(terminal, wire);
    }

    pub(crate) fn finished_wire(&self, terminal: ResourceId) -> Option<&WireResourceId> {
        self.finished.get(&terminal)
    }

    /// The next pane wire id this space would allocate.
    #[must_use]
    pub(super) const fn next_terminal_wire(&self) -> u32 {
        self.terminals.next_wire()
    }

    /// Restore the pane allocator after a graceful upgrade.
    pub(super) const fn set_next_terminal_wire(&mut self, next: u32) {
        self.terminals.set_next(next);
    }

    // -- windows ------------------------------------------------------

    /// Wire id of `session`'s synthetic window, allocating if needed.
    pub(crate) fn intern_window(&mut self, session: SessionId) -> WireWindowId {
        self.windows.intern(session)
    }

    /// Forward lookup without allocating.
    #[must_use]
    pub(super) fn window_wire(&self, session: SessionId) -> Option<WireWindowId> {
        self.windows.wire(session).copied()
    }

    /// Bind a synthetic window mapping from an upgrade blob.
    pub(super) fn bind_window(&mut self, session: SessionId, wire: WireWindowId) {
        self.windows.bind(session, wire);
    }

    /// The next window wire id this space would allocate.
    #[must_use]
    pub(super) const fn next_window_wire(&self) -> u32 {
        self.windows.next_wire()
    }

    /// Restore the window allocator after a graceful upgrade.
    pub(super) const fn set_next_window_wire(&mut self, next: u32) {
        self.windows.set_next(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_core::registry::Registry;

    /// Two distinct handles in each space, from one registry.
    fn two_of_each() -> (Registry, [SessionId; 2], [ResourceId; 2]) {
        let mut state = crate::state::ServerState::new();
        let (s0, t0) = state.seed_session("s0");
        let (s1, t1) = state.seed_session("s1");
        let reg = Registry::new(state.org().clone());
        let s0 = reg
            .session_id(&state.registry().session_key(s0).expect("s0"))
            .expect("s0");
        let s1 = reg
            .session_id(&state.registry().session_key(s1).expect("s1"))
            .expect("s1");
        let t0 = reg
            .resource_id(&state.registry().resource_key(t0).expect("t0"))
            .expect("t0");
        let t1 = reg
            .resource_id(&state.registry().resource_key(t1).expect("t1"))
            .expect("t1");
        (reg, [s0, s1], [t0, t1])
    }

    #[test]
    fn a_damaged_stored_number_does_not_use_up_the_numbers() {
        let (_reg, sessions, terminals) = two_of_each();
        let mut space = IdSpace::new();
        space.skip_to(crate::org_store::FirstFree {
            pane: u32::MAX,
            session: u32::MAX,
        });
        space.reserve_terminals([(terminals[0], u32::MAX - 1)]);
        assert_eq!(
            space.intern_resource(terminals[1]),
            WireResourceId::local(1)
        );
        assert_eq!(space.intern_session(sessions[0]), WireSessionId(1));
    }

    // -- shape parity across the three spaces -------------------------

    #[test]
    fn retiring_does_not_recycle_wire_ids() {
        let (_reg, sessions, terminals) = two_of_each();
        let mut space = IdSpace::new();

        let s0 = space.intern_session(sessions[0]);
        let w0 = space.intern_window(sessions[0]);
        assert_eq!(space.intern_window(sessions[0]), w0, "stable per session");
        space.forget_session(sessions[0]);
        assert!(space.resolve_session(s0).is_none());
        assert!(space.window_wire(sessions[0]).is_none());
        assert_eq!(space.intern_session(sessions[1]), WireSessionId(2));
        assert_eq!(space.intern_window(sessions[1]), WireWindowId(2));

        let t0 = space.intern_resource(terminals[0]);
        assert_eq!(space.retire_terminal(terminals[0]), Some(t0.clone()));
        assert!(space.resource_from_wire(&t0).is_none());
        assert_eq!(
            space.intern_resource(terminals[1]),
            WireResourceId::local(2)
        );
    }

    #[test]
    fn a_reserved_id_goes_to_its_pane_once_and_a_duplicate_is_dropped() {
        let (_reg, _sessions, terminals) = two_of_each();
        let mut space = IdSpace::new();
        space.reserve_terminals([(terminals[0], 4), (terminals[1], 4), (terminals[1], 0)]);
        assert_eq!(
            space.intern_resource(terminals[1]),
            WireResourceId::local(5)
        );
        assert_eq!(
            space.intern_resource(terminals[0]),
            WireResourceId::local(4)
        );
        // Once retired, the pane takes a fresh id like any other.
        space.retire_terminal(terminals[0]);
        assert_eq!(
            space.intern_resource(terminals[0]),
            WireResourceId::local(6)
        );
    }
}
