//! Session names and member counts for one snapshot projection.

use std::collections::HashMap;

use phux_protocol::ids::SessionId;
use phux_protocol::wire::info::SessionSnapshot;

use super::session_of;

/// Count all resource kinds once. As with a linear lookup, the first
/// session name wins if the snapshot repeats a handle.
pub(super) fn sessions(snapshot: &SessionSnapshot) -> HashMap<SessionId, (&str, u32)> {
    let mut index = HashMap::with_capacity(snapshot.sessions.len());
    for session in &snapshot.sessions {
        index
            .entry(session.id)
            .or_insert((session.name.as_str(), 0_u32));
    }
    for resource in &snapshot.resources {
        if let Some((_, count)) = session_of(snapshot, resource).and_then(|id| index.get_mut(&id)) {
            *count = count.saturating_add(1);
        }
    }
    index
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::{ResourceId, ResourceKind, SessionId, WindowId};
    use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

    use super::super::Topology;

    #[test]
    fn membership_and_pane_names_follow_explicit_then_legacy_ownership() {
        let (work, other) = (SessionId::new(1), SessionId::new(2));
        let window = WindowId::new(3);
        let pane = |id| ResourceInfo::new(ResourceId::local(id), window, 80, 24);
        let snapshot = SessionSnapshot::new(work, window, ResourceId::local(1))
            .with_sessions(vec![
                SessionInfo::new(work, "work"),
                SessionInfo::new(other, "other"),
            ])
            .with_windows(vec![WindowInfo::new(window, work, "shell")])
            .with_resources(vec![
                pane(1),
                pane(2).with_session(Some(other)),
                pane(3).with_session(Some(SessionId::new(9))),
                ResourceInfo::resource(ResourceId::local(4), ResourceKind::AgentSession)
                    .with_session(Some(other)),
            ]);
        let topology = Topology::from_snapshot(&snapshot);
        assert_eq!(topology.sessions[0].members, 1);
        assert_eq!(topology.sessions[1].members, 2);
        assert_eq!(topology.panes[0].session_name, "work");
        assert_eq!(topology.panes[1].session_name, "other");
        assert!(topology.panes[2].session_name.is_empty());
    }
}
