//! Bridge between `phux-core` slotmap keys and `phux-protocol` wire ids.
//!
//! Core keys carry in-process generational tags; wire ids are stable `u32`s.
//! The two crates must not depend on each other (ADR-0011), so the bridge
//! lives here, owned by [`IdSpace`](crate::state::IdSpace). `IdBridge` is
//! generic over both, one instance per space; minting differs only through
//! `WireId`.
//!
//! Wire ids start at 1 (0 is a sentinel), are never reused, and
//! `IdBridge::intern` is idempotent. Exhaustion fails fast: minting
//! `u32::MAX` panics (poisoning the state lock) instead of saturating,
//! which would alias every later entity onto one id and misroute I/O.

use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;

use phux_protocol::ids::{
    ResourceId as WireResourceId, SessionId as WireSessionId, WindowId as WireWindowId,
};

/// A wire id an [`IdBridge`] can mint from a raw `u32` (one impl per space).
pub(crate) trait WireId: Clone + Eq + Hash + Debug {}

impl WireId for WireSessionId {}

impl WireId for WireWindowId {}

/// Mints only `ResourceId::Local`: satellite terminals are routed off the
/// wire id and never enter a bridge, so [`IdBridge::resolve`] returns
/// `None` for them by design.
impl WireId for WireResourceId {}

/// Bidirectional core ↔ wire map with a monotonic allocator, reached
/// through [`IdSpace`](crate::state::IdSpace).
#[derive(Debug)]
pub(crate) struct IdBridge<C, W> {
    /// Forward: core slotmap key → wire id.
    forward: HashMap<C, W>,
    /// Wire id → core key, kept consistent with `forward`.
    reverse: HashMap<W, C>,
    /// Next wire id to hand out. Starts at `1`; `0` is reserved.
    next: u32,
}

impl<C, W> Default for IdBridge<C, W>
where
    C: Copy + Eq + Hash,
    W: WireId,
{
    /// Same as [`IdBridge::new`] (a derived `Default` would mint the 0
    /// sentinel).
    fn default() -> Self {
        Self::new()
    }
}

impl<C, W> IdBridge<C, W>
where
    C: Copy + Eq + Hash,
    W: WireId,
{
    /// Build an empty bridge with the allocator at `1`.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            forward: HashMap::new(),
            reverse: HashMap::new(),
            next: 1,
        }
    }

    /// Forward lookup without allocating (borrowed: not every wire id is
    /// `Copy`).
    #[must_use]
    pub(crate) fn wire(&self, core: C) -> Option<&W> {
        self.forward.get(&core)
    }

    /// Reverse lookup; `None` for ids never allocated or since retired.
    #[must_use]
    pub(crate) fn resolve(&self, wire: &W) -> Option<C> {
        self.reverse.get(wire).copied()
    }

    /// Number of currently interned mappings.
    #[must_use]
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.forward.len()
    }
}

/// The wire tag for a kind the server serves.
#[must_use]
pub(crate) const fn wire_kind(
    kind: phux_core::resource::ResourceKind,
) -> phux_protocol::ids::ResourceKind {
    use phux_core::resource::ResourceKind;
    match kind {
        ResourceKind::Terminal => phux_protocol::ids::ResourceKind::Terminal,
        ResourceKind::Process => phux_protocol::ids::ResourceKind::Process,
        ResourceKind::AgentSession => phux_protocol::ids::ResourceKind::AgentSession,
        ResourceKind::AccessibilityTree => phux_protocol::ids::ResourceKind::AccessibilityTree,
        ResourceKind::PixelSurface => phux_protocol::ids::ResourceKind::PixelSurface,
        ResourceKind::Document => phux_protocol::ids::ResourceKind::Document,
    }
}

/// The domain kind a wire tag names, or `None` for one this build does not
/// serve (a typed refusal, not a decode failure).
#[must_use]
pub(crate) const fn core_kind(
    kind: phux_protocol::ids::ResourceKind,
) -> Option<phux_core::resource::ResourceKind> {
    use phux_core::resource::ResourceKind;
    match kind {
        phux_protocol::ids::ResourceKind::Terminal => Some(ResourceKind::Terminal),
        phux_protocol::ids::ResourceKind::Process => Some(ResourceKind::Process),
        phux_protocol::ids::ResourceKind::AgentSession => Some(ResourceKind::AgentSession),
        phux_protocol::ids::ResourceKind::AccessibilityTree => {
            Some(ResourceKind::AccessibilityTree)
        }
        phux_protocol::ids::ResourceKind::PixelSurface => Some(ResourceKind::PixelSurface),
        phux_protocol::ids::ResourceKind::Document => Some(ResourceKind::Document),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_core::ids::ResourceId as CoreResourceId;
    use phux_core::ids::SessionId as CoreSessionId;

    /// The session-space instantiation, which these tests exercise.
    type SessionBridge = IdBridge<CoreSessionId, WireSessionId>;

    fn fresh_core_ids(n: usize) -> (crate::state::ServerState, Vec<CoreSessionId>) {
        let mut state = crate::state::ServerState::new();
        let ids = (0..n)
            .map(|i| state.seed_empty_session(&format!("s{i}")).expect("session"))
            .collect::<Vec<_>>();
        (state, ids)
    }

    fn fresh_core_terminal() -> (crate::state::ServerState, CoreResourceId) {
        let mut state = crate::state::ServerState::new();
        let (_, terminal) = state.seed_session("s");
        (state, terminal)
    }

    #[test]
    fn intern_resolve_and_forget_never_recycle_wire_ids() {
        let (_reg, ids) = fresh_core_ids(3);
        let mut bridge = SessionBridge::default();
        // `Default` starts at 1 like `new`; a derived one would mint the 0 sentinel.
        assert_eq!(bridge.next_wire(), 1);
        assert!(bridge.resolve(&WireSessionId(0)).is_none());
        assert!(bridge.resolve(&WireSessionId(1)).is_none());
        assert_eq!(bridge.forget(ids[0]), None);

        let w0 = bridge.intern(ids[0]);
        assert_eq!(bridge.intern(ids[0]), w0);
        let w1 = bridge.intern(ids[1]);
        assert_eq!(
            (w0, w1, bridge.len()),
            (WireSessionId(1), WireSessionId(2), 2)
        );

        assert_eq!(bridge.forget(ids[0]), Some(w0));
        assert_eq!(bridge.forget(ids[0]), None);
        assert!(bridge.resolve(&w0).is_none() && bridge.wire(ids[0]).is_none());
        assert_eq!(bridge.resolve(&w1), Some(ids[1]));
        assert_eq!(bridge.intern(ids[2]), WireSessionId(3));
    }

    #[test]
    fn terminal_bridge_mints_and_resolves_only_local_ids() {
        let (_reg, terminal) = fresh_core_terminal();
        let mut bridge: IdBridge<CoreResourceId, WireResourceId> = IdBridge::new();
        let wire = bridge.intern(terminal);
        assert_eq!(wire, WireResourceId::local(1));
        let satellite = WireResourceId::satellite("peer", 1);
        assert!(bridge.resolve(&satellite).is_none());
        assert_eq!(bridge.resolve(&wire), Some(terminal));
    }

    #[test]
    #[should_panic(expected = "session wire-id space exhausted")]
    fn intern_mints_u32_max_minus_one_then_panics() {
        let (_reg, ids) = fresh_core_ids(2);
        let mut bridge = SessionBridge::new();
        bridge.set_next(u32::MAX - 1);
        assert_eq!(bridge.intern(ids[0]), WireSessionId(u32::MAX - 1));
        let _ = bridge.intern(ids[1]);
    }

    /// The domain's parent facts restate the protocol catalog's
    /// `ParentRule`: a kind requires a parent exactly when its spawn must
    /// name one. Of the independent kinds, only a Terminal hosts producers.
    #[test]
    fn domain_parent_rules_agree_with_the_protocol_catalog() {
        use phux_core::resource::ResourceKind;
        use phux_protocol::kinds::{KINDS, ParentRule, parent_rule};

        const SERVED: [ResourceKind; 6] = [
            ResourceKind::Terminal,
            ResourceKind::Process,
            ResourceKind::AgentSession,
            ResourceKind::AccessibilityTree,
            ResourceKind::PixelSurface,
            ResourceKind::Document,
        ];
        // Stops compiling when a kind is added, so `SERVED` is revisited.
        const _: () = match ResourceKind::Terminal {
            ResourceKind::Terminal
            | ResourceKind::Process
            | ResourceKind::AgentSession
            | ResourceKind::AccessibilityTree
            | ResourceKind::PixelSurface
            | ResourceKind::Document => {}
        };

        for kind in SERVED {
            assert_eq!(core_kind(wire_kind(kind)), Some(kind));
            let rule = parent_rule(wire_kind(kind));
            assert_eq!(
                kind.requires_parent(),
                rule == ParentRule::Required,
                "{kind}: requires_parent disagrees with the catalog",
            );
            assert_eq!(
                kind.can_parent(),
                rule == ParentRule::Forbidden && kind != ResourceKind::Process,
                "{kind}: can_parent disagrees with the catalog",
            );
        }
        for spec in &KINDS {
            let kind = core_kind(spec.kind).expect("every catalog kind is served");
            assert!(SERVED.contains(&kind), "{kind} is missing from SERVED");
        }
    }
}
