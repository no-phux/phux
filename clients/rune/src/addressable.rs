//! Every resource a person can put on screen, listed once for the sidebar,
//! the palette, cycling and the window title: terminals, then documents
//! (trees, surfaces and typed documents) and the agent sessions a feature
//! draws, each in the server's order.

use std::collections::HashMap;

use phux_client_runtime::control::{
    AgentSessionDescriptor, PaneDescriptor, ResourceDescriptor, Topology,
};
use phux_protocol::ids::{ResourceId, ResourceKind};

use crate::desk::Desk;
use crate::palette::pane_label;

mod memo;
mod presentation;
pub(crate) use memo::Memo;
pub(crate) use presentation::{Identity, Program};

/// One resource that can occupy the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addressable {
    pub id: ResourceId,
    pub label: String,
    /// Its live session; 0 for a hub's satellite resource.
    pub session_id: u32,
    /// The session's name, or a satellite resource's host.
    pub session: String,
    pub kind: ResourceKind,
    /// What a list calls the document when `!kind.is_terminal()`.
    pub mirror: &'static str,
    /// The pane a terminal was started from (`phux.parent/v1`), not split membership.
    pub parent: Option<ResourceId>,
    pub(crate) program: Option<Program>,
    /// An agent session's provider and its own id for the session, as the
    /// server declares them; `None` for every other kind.
    pub(crate) agent: Option<Agent>,
}

/// What an `AgentSession` resource declares about itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Agent {
    /// The terminal that owns this view, distinct from terminal ancestry.
    pub(crate) guardian: Option<ResourceId>,
    /// The provider slug (`opencode`).
    pub(crate) provider: Option<String>,
    /// The provider's own session id.
    pub(crate) native_id: Option<String>,
}

/// The topology's terminals and documents, and its
/// OpenCode agent sessions that name their native session. Any other agent
/// session has no screen of its own, and a kind this build does not know
/// cannot be drawn. Linear in the topology: the window lists it on every
/// sidebar build, so a scan of the panes per resource would grow with the
/// square of the server's terminals.
fn list(topology: &Topology) -> Vec<Addressable> {
    // Reversed so the first entry wins, as a scan would find it.
    let panes: HashMap<_, _> = (topology.panes.iter().rev())
        .map(|pane| (&pane.terminal_id, pane))
        .collect();
    let sessions: HashMap<_, _> = (topology.sessions.iter().rev())
        .map(|session| (session.id, session.name.as_str()))
        .collect();
    let agents: HashMap<_, _> = (topology.agent_sessions.iter().rev())
        .filter(|agent| crate::features::lists(agent))
        .map(|agent| (&agent.id, agent))
        .collect();
    // Terminals first, each group in the server's order; a stable partition
    // avoids the merge buffer a stable sort allocates.
    let mut out = Vec::with_capacity(topology.resources.len());
    for terminals in [true, false] {
        for r in &topology.resources {
            if r.kind.is_terminal() == terminals
                && let Some(addressable) = entry(
                    r,
                    panes.get(&r.id).copied(),
                    sessions.get(&r.session_id).copied(),
                    agents.get(&r.id).copied(),
                )
            {
                out.push(addressable);
            }
        }
    }
    out
}

fn entry(
    r: &ResourceDescriptor,
    pane: Option<&PaneDescriptor>,
    session: Option<&str>,
    agent: Option<&AgentSessionDescriptor>,
) -> Option<Addressable> {
    if !r.kind.is_terminal() && !r.kind.is_document() && agent.is_none() {
        return None;
    }
    let session = r.id.host().map_or_else(
        || session.unwrap_or_default().to_owned(),
        |host| host.as_str().to_owned(),
    );
    let label = pane.map_or_else(
        || {
            r.title
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| kind_name(r.kind))
                .to_owned()
        },
        pane_label,
    );
    Some(Addressable {
        id: r.id.clone(),
        label,
        session_id: r.session_id,
        session,
        kind: r.kind,
        mirror: "Read-only mirror",
        parent: pane.and_then(|pane| pane.parent.clone()),
        program: pane.map(Program::of),
        agent: agent.map(|agent| Agent {
            guardian: agent.parent.clone(),
            provider: agent.provider.clone(),
            native_id: agent.native_id.clone(),
        }),
    })
}

/// What an unnamed document is called.
const fn kind_name(kind: ResourceKind) -> &'static str {
    match kind {
        ResourceKind::AccessibilityTree => "Accessibility tree",
        ResourceKind::AgentSession => "OpenCode session",
        ResourceKind::PixelSurface => "Surface",
        ResourceKind::Terminal => "Terminal",
        _ => "Document",
    }
}

impl Desk {
    /// [`Self::addressable`]'s entry for `id`, without naming every other
    /// resource: the window title asks on every poll.
    pub fn addressable_of(&self, id: &ResourceId) -> Option<Addressable> {
        let topology = self.connection.topology.as_ref()?;
        // Desktop captions, phone chrome and OpenCode ask for one pane on
        // streamed frames. Only a full inventory needs the three indexes.
        let resource = topology.resources.iter().find(|r| &r.id == id)?;
        let agent = topology
            .agent_sessions
            .iter()
            .find(|a| &a.id == id && crate::features::lists(a));
        let r = entry(
            resource,
            topology.pane(id),
            topology
                .session(resource.session_id)
                .map(|s| s.name.as_str()),
            agent,
        )?;
        let org = std::cell::OnceCell::new();
        let verdict = self.verdict(&r, &org);
        verdict.apply(r)
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::{SessionId, WindowId};
    use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};

    use super::*;

    #[test]
    fn terminals_then_documents_each_named_and_placed() {
        let (work, docs) = (SessionId::new(1), SessionId::new(2));
        let id = ResourceId::local;
        let resource = |n, kind, session| {
            ResourceInfo::new(id(n), WindowId::new(0), 0, 0)
                .with_kind(kind)
                .with_session(session)
        };
        let snapshot = SessionSnapshot::new(work, WindowId::new(1), id(1))
            .with_sessions(vec![
                SessionInfo::new(work, "work"),
                SessionInfo::new(docs, "docs"),
            ])
            .with_resources(vec![
                resource(5, ResourceKind::Document, Some(docs)).with_title(Some("notes".into())),
                ResourceInfo::new(id(1), WindowId::new(1), 80, 24)
                    .with_session(Some(work))
                    .with_title(Some("vim".into())),
                resource(4, ResourceKind::AgentSession, Some(work)),
                resource(3, ResourceKind::PixelSurface, Some(work)),
                resource(2, ResourceKind::AccessibilityTree, Some(docs)),
                resource(9, ResourceKind::Unknown { tag: 90 }, Some(work)),
                ResourceInfo::new(ResourceId::satellite("box", 7), WindowId::new(0), 0, 0)
                    .with_kind(ResourceKind::PixelSurface)
                    .with_title(Some("display".into())),
            ]);
        let mut desk = crate::test_support::window();
        desk.connection.topology = Some(Topology::from_snapshot(&snapshot));
        let all = desk.addressable();
        for id in [
            id(1),
            id(5),
            id(2),
            id(3),
            id(4),
            id(9),
            ResourceId::satellite("box", 7),
            id(42),
        ] {
            let found = all.iter().find(|r| r.id == id).cloned();
            assert_eq!(desk.addressable_of(&id), found, "{id}");
        }
        // A session rename must reach the caption without waiting
        // for the next inventory build.
        let topology = desk.connection.topology.as_mut().unwrap();
        topology
            .sessions
            .iter_mut()
            .find(|s| s.id == work.get())
            .unwrap()
            .name = "renamed".into();
        let refreshed = desk.addressable_of(&id(1)).unwrap();
        assert_eq!(refreshed.session, "renamed");
        assert_eq!(desk.addressable().first(), Some(&refreshed));
        let listed: Vec<_> = list(&Topology::from_snapshot(&snapshot))
            .into_iter()
            .map(|r| (r.id.to_string(), r.label, r.session, r.kind))
            .collect();
        let row = |id: &str, label: &str, session: &str, kind| {
            (id.to_owned(), label.to_owned(), session.to_owned(), kind)
        };
        assert_eq!(
            listed,
            [
                row("@1", "vim", "work", ResourceKind::Terminal),
                row("@5", "notes", "docs", ResourceKind::Document),
                row("@3", "Surface", "work", ResourceKind::PixelSurface),
                row(
                    "@2",
                    "Accessibility tree",
                    "docs",
                    ResourceKind::AccessibilityTree
                ),
                row("box/@7", "display", "box", ResourceKind::PixelSurface),
            ]
        );
    }
}
