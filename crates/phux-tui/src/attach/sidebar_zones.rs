//! The sidebar's cross-session projections (Agents, Sessions): pure
//! functions over the driver's peer caches, with no new wire surface.
//! A CLI-created session has no persisted TUI layout until a TUI
//! visits it, so the server window/resource graph is its inventory until then.

use std::collections::{BTreeSet, HashMap, HashSet};

use phux_core::project_identity::SessionProject;

use phux_client::session_order;
use phux_protocol::ids::{ResourceId, SessionId, SessionKey};
use phux_protocol::wire::info::{HostInventory, ResourceInfo, SessionInfo, WindowInfo};

use crate::layout::ArrangementDoc;
use crate::render::chrome::sidebar::{AgentEntry, SessionRosterEntry, attention_rank};
use phux_client::agent_meta::{AgentAttention, AgentMetaState, AgentRecord};

use super::review::ReviewIndex;

/// The peer-wide state the sidebar's cross-session zones project from.
#[derive(Clone, Copy)]
pub(super) struct PeerInputs<'a> {
    /// The serving server's own hostname, never the TUI process's hostname.
    pub serving_host: Option<&'a str>,
    /// Which machine this process attached to, when the CLI
    /// recorded one. `None` (tests, embedders) draws no machine segments.
    pub origin: Option<&'a crate::attach::hosts::AttachOrigin>,
    /// The hosts provider's rows, the attached machine included.
    pub remote_hosts: &'a [phux_core::host_list::HostJson],
    /// Host-qualified satellite inventories, separate from local session ids.
    pub hosts: &'a [HostInventory],
    /// The server's session graph, from the `ATTACHED` snapshot.
    pub sessions: &'a [SessionInfo],
    /// Which of those sessions this client is attached to.
    pub focused_session: Option<SessionId>,
    /// Windows from the same snapshot graph: a legacy server's tab grouping,
    /// and the session join for a resource that reports no session.
    pub windows: &'a [WindowInfo],
    /// Resources from the same snapshot graph, joined to their session with
    /// [`resource_session`].
    pub resources: &'a [ResourceInfo],
    /// Each peer session's persisted pane tree.
    pub foreign_layouts: &'a HashMap<SessionId, ArrangementDoc>,
    /// Each peer pane's `phux.agent/v1` record.
    pub foreign_agents: &'a HashMap<ResourceId, AgentRecord>,
    /// Peer panes that raised an ADR-0035 `Asked`.
    pub foreign_attention: &'a HashSet<ResourceId>,
    /// What those peer panes asked, when known.
    pub foreign_questions: &'a HashMap<ResourceId, String>,
    /// `phux.session.project/v1` tags, keyed by session id.
    pub project_tags: &'a HashMap<SessionId, String>,
    /// The stored session order (`phux.session-order/v1`), first on top.
    pub session_order: &'a [SessionKey],
    /// Project group keys collapsed in this client's sidebar.
    pub collapsed_projects: &'a BTreeSet<String>,
    /// Connection-lifetime review index. Peer rows read `seen`
    /// from here instead of hardcoding unseen.
    pub review: &'a ReviewIndex,
}

/// The session `info` belongs to: its `session` facet, else its legacy
/// window's ([`phux_client::resource::session_of`] for the cached graph).
pub(in crate::attach) fn resource_session(
    info: &ResourceInfo,
    windows: &[WindowInfo],
) -> Option<SessionId> {
    info.session.or_else(|| {
        windows
            .iter()
            .find(|window| window.id == info.window_id)
            .map(|window| window.session_id)
    })
}

/// The Terminal-kind resources of `session` in the cached graph.
pub(in crate::attach) fn session_terminal_ids(
    resources: &[ResourceInfo],
    windows: &[WindowInfo],
    session: SessionId,
) -> Vec<ResourceId> {
    resources
        .iter()
        .filter(|info| info.kind.is_terminal())
        .filter(|info| resource_session(info, windows) == Some(session))
        .map(|info| info.id.clone())
        .collect()
}

impl<'a> PeerInputs<'a> {
    /// How many terminals each session holds in the cached graph.
    pub(in crate::attach) fn terminal_counts(&self) -> HashMap<SessionId, usize> {
        let mut counts = HashMap::new();
        for info in self.resources.iter().filter(|info| info.kind.is_terminal()) {
            if let Some(session) = resource_session(info, self.windows) {
                *counts.entry(session).or_insert(0) += 1;
            }
        }
        counts
    }

    /// Whether the cached graph reports each resource's session,
    /// as [`phux_client::resource::reports_sessions`].
    pub(in crate::attach) fn reports_sessions(&self) -> bool {
        self.resources
            .iter()
            .any(|info| info.id.is_local() && info.session.is_some())
    }

    /// Every hosts-provider machine except the attached one, in
    /// provider order. Empty when the CLI recorded no origin.
    pub(super) fn other_machines(&self) -> Vec<&'a phux_core::host_list::HostJson> {
        self.origin.map_or_else(Vec::new, |origin| {
            crate::attach::hosts::other_hosts(self.remote_hosts, origin)
        })
    }

    /// The peer sessions in the stored order, the rest in the graph's.
    fn ordered_sessions(&self) -> Vec<&SessionInfo> {
        let mut sessions: Vec<_> = self.sessions.iter().collect();
        sessions.sort_by_key(|s| s.id);
        session_order::arrange(&mut sessions, self.session_order);
        sessions
    }
}

/// One peer terminal as the Agents list visits it.
struct PeerLeaf {
    window: usize,
    pane: Option<usize>,
    id: ResourceId,
    window_name: String,
}

/// A persisted TUI workspace with at least one window. An empty entry is
/// treated as missing so the server graph can still name the session's panes.
fn persisted_layout<'a>(
    peers: &'a PeerInputs<'_>,
    session: SessionId,
) -> Option<&'a ArrangementDoc> {
    peers
        .foreign_layouts
        .get(&session)
        .filter(|ws| !ws.groups.is_empty())
}

/// Every pane of `workspace` as `(window index, dfs ordinal, id)`.
fn leaves_with_position(workspace: &ArrangementDoc) -> Vec<(usize, usize, ResourceId)> {
    let mut out = Vec::new();
    for (w, window) in workspace.groups.iter().enumerate() {
        if let Some(tree) = window.state.tree.as_ref() {
            for (p, id) in crate::layout::leaves(tree).into_iter().enumerate() {
                out.push((w, p, id));
            }
        }
    }
    out
}

/// Peer terminals in stable session/window/leaf order, from a persisted
/// layout when it has windows, else the server graph. Pane ordinals exist
/// only for layout-backed leaves.
fn peer_leaves(peers: &PeerInputs<'_>, session: &SessionInfo) -> Vec<PeerLeaf> {
    if let Some(layout) = persisted_layout(peers, session.id) {
        return leaves_with_position(layout)
            .into_iter()
            .map(|(window, pane, id)| PeerLeaf {
                window,
                pane: Some(pane),
                id,
                window_name: session.name.clone(),
            })
            .collect();
    }
    graph_leaves(peers, session.id)
}

/// A session's terminals from the server graph. One that names its session
/// sits in the first tab; a legacy window orders and names the rest.
fn graph_leaves(peers: &PeerInputs<'_>, session: SessionId) -> Vec<PeerLeaf> {
    let mut out: Vec<(u16, u32, PeerLeaf)> = peers
        .resources
        .iter()
        .filter(|info| info.kind.is_terminal())
        .filter(|info| resource_session(info, peers.windows) == Some(session))
        .map(|info| {
            let window = info
                .session
                .is_none()
                .then(|| peers.windows.iter().find(|w| w.id == info.window_id))
                .flatten();
            let index = window.map_or(0, |w| w.index);
            let window_name = match (window, info.session) {
                (Some(window), _) => window.name.clone(),
                (None, Some(_)) => ArrangementDoc::default().default_group_name(),
                (None, None) => String::new(),
            };
            let leaf = PeerLeaf {
                window: usize::from(index),
                pane: None,
                id: info.id.clone(),
                window_name,
            };
            (index, window.map_or(0, |w| w.id.get()), leaf)
        })
        .collect();
    out.sort_by(|a, b| (a.0, a.1, &a.2.id).cmp(&(b.0, b.1, &b.2.id)));
    out.into_iter().map(|(_, _, leaf)| leaf).collect()
}

/// Resource identities the foreign agent cache should retain: layout leaves
/// when a TUI workspace exists, otherwise the server graph's terminals.
pub(super) fn foreign_terminal_ids(peers: &PeerInputs<'_>) -> HashSet<ResourceId> {
    let mut ids: HashSet<ResourceId> = peers
        .ordered_sessions()
        .into_iter()
        .filter(|session| Some(session.id) != peers.focused_session)
        .flat_map(|session| peer_leaves(peers, session))
        .map(|leaf| leaf.id)
        .collect();
    ids.extend(satellite_terminal_ids(peers));
    ids
}

/// Satellite terminals from the federated graph, not leaves of a
/// local layout, so their agent records get subscribed.
pub(super) fn satellite_terminal_ids<'a>(
    peers: &'a PeerInputs<'_>,
) -> impl Iterator<Item = ResourceId> + 'a {
    peers
        .resources
        .iter()
        .filter(|resource| resource.kind.is_terminal() && resource.id.host().is_some())
        .map(|resource| resource.id.clone())
}

/// Every session, current included, with its serving host. One with no
/// cached layout gets zero counts; satellite counts are unknown.
pub(super) fn session_roster(
    peers: &PeerInputs<'_>,
    local: &[AgentEntry],
) -> Vec<SessionRosterEntry> {
    let mut out = Vec::new();
    let mut projects: Vec<RowProject<'_>> = Vec::new();
    let here = peers
        .origin
        .and_then(|origin| {
            crate::attach::hosts::origin_label(peers.remote_hosts, origin, peers.serving_host)
        })
        .or_else(|| peers.serving_host.map(str::to_owned))
        .unwrap_or_else(|| "this server".to_owned());
    for session in peers.ordered_sessions() {
        let mut entry = SessionRosterEntry {
            name: session.name.clone(),
            id: Some(session.id),
            host: here.clone(),
            active: Some(session.id) == peers.focused_session,
            route_host: None,
            switch_host: None,
            selectable: true,
            blocked: 0,
            working: 0,
            done_unvisited: 0,
            settled: 0,
            unknown: 0,
            satellite: false,
            group: None,
            linked: false,
        };
        if entry.active {
            summarize_local_agents(&mut entry, local);
        } else {
            count_peer_leaves(&mut entry, &peer_leaves(peers, session), peers);
        }
        out.push(entry);
        projects.push(RowProject {
            project: phux_client::project_identity::of_session(session),
            link: phux_client::project_identity::link_of_session(session),
            label: peers.project_tags.get(&session.id).map(String::as_str),
        });
    }
    let satellites = satellite_roster(peers.hosts);
    projects.extend(satellites.iter().map(|_| RowProject::default()));
    out.extend(satellites);
    for (entry, session) in machine_roster(&peers.other_machines()) {
        out.push(entry);
        projects.push(RowProject {
            project: session.and_then(|session| session.project.clone()),
            link: session.and_then(|session| session.project_link.as_deref()),
            label: None,
        });
    }
    group_roster(&out, &projects, peers.collapsed_projects)
}

/// What groups one roster row.
#[derive(Default)]
struct RowProject<'a> {
    project: Option<SessionProject>,
    link: Option<&'a str>,
    label: Option<&'a str>,
}

/// Project groups of two or more rows first, in first-appearance order;
/// then every other row in its place. A collapsed group keeps its first
/// row, the current session, and any session that needs you.
fn group_roster(
    entries: &[SessionRosterEntry],
    projects: &[RowProject<'_>],
    collapsed: &BTreeSet<String>,
) -> Vec<SessionRosterEntry> {
    use phux_client::project_groups::{Block, GroupRow, group_rows};
    let rows: Vec<GroupRow<'_>> = entries
        .iter()
        .zip(projects)
        .map(|(entry, row)| GroupRow {
            project: row.project.as_ref(),
            link: row.link,
            label: row.label,
            needs_you: entry.blocked,
        })
        .collect();
    let mut grouped = Vec::new();
    let mut singles = Vec::new();
    for block in group_rows(&rows, 2) {
        let block = match block {
            Block::Single(index) => {
                singles.push(index);
                continue;
            }
            Block::Project(block) => block,
        };
        let is_collapsed = collapsed.contains(&block.key);
        let first = block.members.first().map(|member| member.index);
        let visible = block.visible(is_collapsed, |index| {
            Some(index) == first || entries[index].active || entries[index].blocked > 0
        });
        let group = crate::render::chrome::sidebar::RosterGroup {
            hidden: block.members.len() - visible.len(),
            key: block.key,
            name: block.name,
            collapsed: is_collapsed,
            needs_you: block.needs_you,
        };
        grouped.extend(visible.into_iter().map(|member| SessionRosterEntry {
            group: Some(group.clone()),
            linked: member.linked,
            ..entries[member.index].clone()
        }));
    }
    grouped.extend(singles.into_iter().map(|index| entries[index].clone()));
    grouped
}

/// How many panes of each peer session want a person (the roster's top
/// rung: blocked, or asking), for the sessions with any. The focused
/// session's panes are local state, so it is never counted here.
pub(super) fn peer_needs_you(peers: &PeerInputs<'_>) -> HashMap<SessionId, usize> {
    peers
        .sessions
        .iter()
        .filter(|session| Some(session.id) != peers.focused_session)
        .filter_map(|session| {
            let mut entry = SessionRosterEntry::default();
            count_peer_leaves(&mut entry, &peer_leaves(peers, session), peers);
            (entry.blocked > 0).then_some((session.id, entry.blocked))
        })
        .collect()
}

/// One segment per other machine, in provider order; a session
/// row commits `switch-host`. An unreachable machine keeps its segment with
/// a placeholder. Agent counts are unknown across machines, so all are zero.
fn machine_roster<'a>(
    hosts: &[&'a phux_core::host_list::HostJson],
) -> Vec<(
    SessionRosterEntry,
    Option<&'a phux_core::session_list::SessionJson>,
)> {
    let mut out = Vec::new();
    for host in hosts {
        let base = SessionRosterEntry {
            host: host.label.clone(),
            switch_host: Some(host.name.clone()),
            selectable: host.reachable,
            ..SessionRosterEntry::default()
        };
        if !host.reachable {
            out.push((
                SessionRosterEntry {
                    name: "down".to_owned(),
                    ..base
                },
                None,
            ));
            continue;
        }
        if host.sessions.is_empty() {
            out.push((
                SessionRosterEntry {
                    name: "no sessions".to_owned(),
                    selectable: false,
                    ..base
                },
                None,
            ));
            continue;
        }
        out.extend(host.sessions.iter().map(|session| {
            (
                SessionRosterEntry {
                    name: session.name.clone(),
                    ..base.clone()
                },
                Some(session),
            )
        }));
    }
    out
}

/// Share the current-session summary between live and headless chrome.
pub(super) fn summarize_local_agents(entry: &mut SessionRosterEntry, agents: &[AgentEntry]) {
    for agent in agents {
        count_rank(
            entry,
            attention_rank(agent.state, agent.attention, agent.seen),
        );
    }
}

/// A remote pane does not change the host of the session containing it.
fn count_peer_leaves(entry: &mut SessionRosterEntry, leaves: &[PeerLeaf], peers: &PeerInputs<'_>) {
    for leaf in leaves {
        if !leaf.id.is_local() {
            entry.unknown += 1;
            continue;
        }
        let asked = peers.foreign_attention.contains(&leaf.id);
        let (state, attention) =
            peers
                .foreign_agents
                .get(&leaf.id)
                .map_or((AgentMetaState::Unknown, asked), |r| {
                    (
                        r.state,
                        asked || r.effective_attention() == AgentAttention::High,
                    )
                });
        count_rank(
            entry,
            attention_rank(state, attention, peers.review.is_seen(&leaf.id)),
        );
    }
}

const fn count_rank(entry: &mut SessionRosterEntry, rank: u8) {
    match rank {
        4 => entry.blocked += 1,
        3 => entry.done_unvisited += 1,
        2 => entry.working += 1,
        1 => entry.settled += 1,
        _ => entry.unknown += 1,
    }
}

/// Satellite session ids are host-local; never merge them with local ids.
fn satellite_roster(hosts: &[HostInventory]) -> Vec<SessionRosterEntry> {
    let mut hosts: Vec<_> = hosts.iter().collect();
    hosts.sort_by(|a, b| a.host.as_str().cmp(b.host.as_str()));
    let mut out = Vec::new();
    for host in hosts {
        let base = SessionRosterEntry {
            host: host.host.to_string(),
            route_host: Some(host.host.to_string()),
            satellite: true,
            selectable: host.is_reachable(),
            ..SessionRosterEntry::default()
        };
        if !host.is_reachable() {
            out.push(SessionRosterEntry {
                name: "down".to_owned(),
                ..base
            });
            continue;
        }
        let mut sessions: Vec<_> = host.sessions.iter().collect();
        sessions.sort_by_key(|s| s.id);
        out.extend(sessions.into_iter().map(|session| SessionRosterEntry {
            name: session.name.clone(),
            unknown: usize::from(session.pane_count),
            ..base.clone()
        }));
    }
    out
}

mod agent_rows;
pub(super) use agent_rows::{needs_you_queue, satellite_agent_rows};

#[cfg(test)]
mod tests;
