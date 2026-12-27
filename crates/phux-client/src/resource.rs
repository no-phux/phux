//! Resource kinds as a client sees them in a `GET_STATE` snapshot (ADR-0102).
//!
//! The one place the client decides which entries are panes (Terminal-kind)
//! and which are `AgentSession` children bound to one, and the one join from
//! a resource to the session it belongs to ([`session_of`]).

use phux_protocol::ids::{ResourceId, ResourceKind, SessionId};
use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};

// The `phux resource` verbs: resumable exit wait, inspection, methods.
pub mod cursor;
pub mod document;
pub mod execution;
pub mod methods;
pub mod show;
pub mod wait;

/// A document's producer as the `--json` documents spell it: `connected`
/// or `gone`; `None` for another kind or an older server.
#[must_use]
pub(crate) fn producer_name(info: &ResourceInfo) -> Option<&'static str> {
    info.producer_connected
        .map(|up| if up { "connected" } else { "gone" })
}

/// The `snake_case` name of the Terminal kind, as `phux ls --json` spells it.
pub const TERMINAL: &str = "terminal";
/// The `snake_case` name of the `AgentSession` kind.
pub const AGENT_SESSION: &str = "agent_session";

/// The `snake_case` name of `kind`.
#[must_use]
pub(crate) const fn kind_name(kind: ResourceKind) -> &'static str {
    kind.as_str()
}

/// Whether `info` is a Terminal-kind resource — a pane.
#[must_use]
pub(crate) fn is_terminal(info: &ResourceInfo) -> bool {
    info.kind == ResourceKind::Terminal
}

/// Whether `info` is an `AgentSession` resource.
#[must_use]
pub(crate) fn is_agent_session(info: &ResourceInfo) -> bool {
    info.kind == ResourceKind::AgentSession
}

/// The resource `id` names, of any kind.
#[must_use]
pub(crate) fn find<'a>(snapshot: &'a SessionSnapshot, id: &ResourceId) -> Option<&'a ResourceInfo> {
    snapshot.resources.iter().find(|info| info.id == *id)
}

/// The session `id` belongs to.
///
/// The snapshot's `session` facet, or, from a server that predates it, the
/// session of the legacy window the resource sits in. `None` for a resource
/// the snapshot does not list, or one whose session it cannot name (a
/// satellite resource behind a hub).
#[must_use]
pub(crate) fn session_of(snapshot: &SessionSnapshot, id: &ResourceId) -> Option<SessionId> {
    session_of_info(snapshot, find(snapshot, id)?)
}

/// Whether the snapshot's server reports each resource's session.
///
/// Some local resource carries the `RESOURCE_SESSION` facet (ADR-0161 §7).
/// Such a server's legacy windows are synthesized, one per non-empty
/// session, so a client reads nothing from them.
#[must_use]
pub(crate) fn reports_sessions(snapshot: &SessionSnapshot) -> bool {
    snapshot
        .resources
        .iter()
        .any(|info| info.id.is_local() && info.session.is_some())
}

/// [`session_of`] for a resource already in hand. A satellite resource's
/// `session` facet names a session on the satellite, never one of these.
pub(crate) fn session_of_info(
    snapshot: &SessionSnapshot,
    info: &ResourceInfo,
) -> Option<SessionId> {
    if !info.id.is_local() {
        return None;
    }
    info.session.or_else(|| {
        snapshot
            .windows
            .iter()
            .find(|window| window.id == info.window_id)
            .map(|window| window.session_id)
    })
}

/// Every resource of any kind that belongs to `session`, in snapshot order.
pub(crate) fn in_session(
    snapshot: &SessionSnapshot,
    session: SessionId,
) -> impl Iterator<Item = &ResourceInfo> {
    snapshot
        .resources
        .iter()
        .filter(move |info| session_of_info(snapshot, info) == Some(session))
}

/// Every Terminal-kind resource that belongs to `session`, in snapshot order.
pub(crate) fn terminals_in(
    snapshot: &SessionSnapshot,
    session: SessionId,
) -> impl Iterator<Item = &ResourceInfo> {
    in_session(snapshot, session).filter(|info| is_terminal(info))
}

/// Every Terminal-kind resource, in snapshot order.
pub fn terminals(snapshot: &SessionSnapshot) -> impl Iterator<Item = &ResourceInfo> {
    snapshot.resources.iter().filter(|info| is_terminal(info))
}

/// Every live `AgentSession` child of `parent`, in snapshot order.
pub(crate) fn children_of<'a>(
    snapshot: &'a SessionSnapshot,
    parent: &'a ResourceId,
) -> impl Iterator<Item = &'a ResourceInfo> + 'a {
    snapshot
        .resources
        .iter()
        .filter(move |info| is_agent_session(info) && info.parent.as_ref() == Some(parent))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_protocol::ids::{SessionId, WindowId};

    fn snapshot() -> SessionSnapshot {
        let window = WindowId::new(1);
        SessionSnapshot::new(SessionId::new(1), window, ResourceId::local(7)).with_resources(vec![
            ResourceInfo::new(ResourceId::local(7), window, 80, 24),
            ResourceInfo::new(ResourceId::local(8), window, 80, 24),
            ResourceInfo::new(ResourceId::local(9), window, 0, 0)
                .with_kind(ResourceKind::AgentSession)
                .with_parent(Some(ResourceId::local(7))),
            ResourceInfo::new(ResourceId::local(10), window, 0, 0)
                .with_kind(ResourceKind::AgentSession)
                .with_parent(Some(ResourceId::local(8))),
            ResourceInfo::new(ResourceId::local(11), window, 0, 0)
                .with_kind(ResourceKind::AgentSession)
                .with_parent(Some(ResourceId::local(8))),
        ])
    }

    #[test]
    fn kinds_split_panes_from_children() {
        let snap = snapshot();
        let panes: Vec<_> = terminals(&snap).map(|info| info.id.clone()).collect();
        assert_eq!(panes, [ResourceId::local(7), ResourceId::local(8)]);
        let children: Vec<_> = children_of(&snap, &ResourceId::local(8))
            .map(|info| info.id.clone())
            .collect();
        assert_eq!(children, [ResourceId::local(10), ResourceId::local(11)]);
        assert_eq!(kind_name(ResourceKind::Terminal), "terminal");
        assert_eq!(kind_name(ResourceKind::AgentSession), "agent_session");
        assert_eq!(
            kind_name(ResourceKind::AccessibilityTree),
            "accessibility_tree"
        );
        assert_eq!(kind_name(ResourceKind::PixelSurface), "pixel_surface");
        assert_eq!(kind_name(ResourceKind::Unknown { tag: 255 }), "unknown");
    }

    /// The `session` facet wins; a server that predates it is joined through
    /// its legacy window.
    #[test]
    fn session_of_prefers_the_session_facet_and_falls_back_to_the_window() {
        use phux_protocol::wire::info::WindowInfo;
        let window = WindowId::new(4);
        let snap = SessionSnapshot::new(SessionId::new(1), window, ResourceId::local(1))
            .with_windows(vec![WindowInfo::new(window, SessionId::new(2), "window-0")])
            .with_resources(vec![
                ResourceInfo::new(ResourceId::local(1), window, 80, 24)
                    .with_session(Some(SessionId::new(3))),
                ResourceInfo::new(ResourceId::local(2), window, 80, 24),
                ResourceInfo::new(ResourceId::local(5), WindowId::new(99), 80, 24),
            ]);
        assert_eq!(
            session_of(&snap, &ResourceId::local(1)),
            Some(SessionId::new(3))
        );
        assert_eq!(
            session_of(&snap, &ResourceId::local(2)),
            Some(SessionId::new(2))
        );
        assert_eq!(session_of(&snap, &ResourceId::local(5)), None);
        assert_eq!(session_of(&snap, &ResourceId::local(6)), None);
        let in_two: Vec<_> = terminals_in(&snap, SessionId::new(2))
            .map(|info| info.id.clone())
            .collect();
        assert_eq!(in_two, [ResourceId::local(2)]);
    }

    #[test]
    fn recent_terminal_reads_recent_input_then_the_legacy_window() {
        use phux_protocol::wire::info::WindowInfo;
        let session = SessionId::new(1);
        let window = WindowId::new(1);
        let local = ResourceId::local;
        let pane = |n| ResourceInfo::new(local(n), window, 80, 24).with_session(Some(session));
        let snap = |windows| {
            SessionSnapshot::new(session, window, local(1))
                .with_windows(windows)
                .with_resources(vec![
                    pane(1),
                    pane(2),
                    pane(3).with_kind(ResourceKind::AgentSession),
                    pane(4).with_session(Some(SessionId::new(2))),
                ])
        };
        let focused = |n| {
            vec![WindowInfo::new(window, session, "window-0").with_active_resource(Some(local(n)))]
        };
        let plain = SessionInfo::new(session, "work");
        let recent = |n| plain.clone().with_recent_input(Some(local(n)));

        assert_eq!(
            recent_terminal(&snap(focused(1)), &recent(2)),
            Some(local(2))
        );
        assert_eq!(recent_terminal(&snap(focused(2)), &plain), Some(local(2)));
        assert_eq!(recent_terminal(&snap(Vec::new()), &plain), None);
        // A target that is not a live Terminal of the session is skipped:
        // a child resource, another session's pane, a pane that is gone.
        for stale in [3, 4, 9] {
            assert_eq!(recent_terminal(&snap(Vec::new()), &recent(stale)), None);
            assert_eq!(
                recent_terminal(&snap(focused(2)), &recent(stale)),
                Some(local(2))
            );
            assert_eq!(recent_terminal(&snap(focused(stale)), &plain), None);
        }
    }
}
