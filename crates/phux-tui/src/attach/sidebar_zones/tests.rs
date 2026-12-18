use super::*;
use crate::layout::ArrangementDoc;
use phux_protocol::ids::WindowId;

mod machines;
mod projects;

fn sinfo(id: u32, name: &str) -> SessionInfo {
    SessionInfo::new(SessionId::new(id), name).with_window_count(1)
}

fn record(name: &str, state: AgentMetaState) -> AgentRecord {
    AgentRecord {
        name: name.to_owned(),
        state,
        ..AgentRecord::default()
    }
}

fn local_row(name: &str, state: AgentMetaState) -> AgentEntry {
    AgentEntry {
        session: None,
        session_id: None,
        resource: None,
        window: 0,
        window_name: "here".to_owned(),
        pane: Some(0),
        name: name.to_owned(),
        state,
        attention: false,
        host: None,
        seen: false,
        unseen: None,
    }
}

fn graph_window(
    session: u32,
    window_id: u32,
    index: u16,
    name: &str,
    leaf: ResourceId,
) -> WindowInfo {
    WindowInfo::new(WindowId::new(window_id), SessionId::new(session), name)
        .with_index(index)
        .with_active_resource(Some(leaf))
}

fn graph_resource(id: ResourceId, window: u32) -> ResourceInfo {
    ResourceInfo::new(id, WindowId::new(window), 80, 24)
}

struct Fixture {
    sessions: Vec<SessionInfo>,
    windows: Vec<WindowInfo>,
    resources: Vec<ResourceInfo>,
    layouts: HashMap<SessionId, ArrangementDoc>,
    agents: HashMap<ResourceId, AgentRecord>,
    attention: HashSet<ResourceId>,
    questions: HashMap<ResourceId, String>,
    project_tags: HashMap<SessionId, String>,
    collapsed: BTreeSet<String>,
    review: ReviewIndex,
}

impl Fixture {
    fn mini_roster(
        &self,
        remote_hosts: &[phux_core::host_list::HostJson],
    ) -> Vec<SessionRosterEntry> {
        let origin = crate::attach::hosts::AttachOrigin::Remote("mini".to_owned());
        let peers = PeerInputs {
            origin: Some(&origin),
            remote_hosts,
            ..self.inputs()
        };
        session_roster(&peers, &[])
    }

    fn inputs(&self) -> PeerInputs<'_> {
        PeerInputs {
            serving_host: Some("mini"),
            origin: None,
            remote_hosts: &[],
            hosts: &[],
            sessions: &self.sessions,
            focused_session: Some(SessionId::new(1)),
            windows: &self.windows,
            resources: &self.resources,
            foreign_layouts: &self.layouts,
            foreign_agents: &self.agents,
            foreign_attention: &self.attention,
            foreign_questions: &self.questions,
            project_tags: &self.project_tags,
            session_order: &[],
            collapsed_projects: &self.collapsed,
            review: &self.review,
        }
    }
}

/// One peer session, `peer`, holding two panes.
fn fixture() -> Fixture {
    let mut ws = ArrangementDoc::single(ResourceId::local(10));
    ws.add_group("two".to_owned(), ResourceId::local(11));
    let mut layouts = HashMap::new();
    layouts.insert(SessionId::new(2), ws);
    Fixture {
        sessions: vec![sinfo(1, "here"), sinfo(2, "peer")],
        windows: vec![
            graph_window(2, 10, 0, "main", ResourceId::local(10)),
            graph_window(2, 11, 1, "two", ResourceId::local(11)),
        ],
        resources: vec![
            graph_resource(ResourceId::local(10), 10),
            graph_resource(ResourceId::local(11), 11),
        ],
        layouts,
        project_tags: HashMap::new(),
        collapsed: BTreeSet::new(),
        agents: HashMap::new(),
        attention: HashSet::new(),
        questions: HashMap::new(),
        review: ReviewIndex::default(),
    }
}

fn machine(
    name: &str,
    label: &str,
    kind: phux_core::host_list::HostKind,
    reachable: bool,
    sessions: &[&str],
) -> phux_core::host_list::HostJson {
    phux_core::host_list::HostJson {
        name: name.to_owned(),
        label: label.to_owned(),
        kind,
        endpoint: None,
        reachable,
        error: (!reachable).then(|| "timed out".to_owned()),
        sessions: sessions
            .iter()
            .map(|session| phux_core::session_list::SessionJson {
                name: (*session).to_owned(),
                windows: 1,
                attached: false,
                attached_clients: 0,
                keep_empty: false,
                empty: false,
                lifetime: None,
                members: 0,
                exec: phux_core::session_list::ExecCounts::default(),
                ..Default::default()
            })
            .collect(),
    }
}

/// A peer changing state cannot jump ahead of an existing local row.
#[test]
fn a_peers_blocked_agent_keeps_its_session_order() {
    let mut f = fixture();
    f.agents.insert(
        ResourceId::local(10),
        record("claude", AgentMetaState::Blocked),
    );

    let rows = needs_you_queue(
        vec![local_row("codex", AgentMetaState::Working)],
        &f.inputs(),
    );

    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[1].name, "claude",
        "the blocked peer stays in its session position: {rows:?}"
    );
    assert_eq!(
        rows[1].session.as_deref(),
        Some("peer"),
        "and it carries the session a click must switch to"
    );
    assert_eq!(
        rows[1].session_id,
        Some(SessionId::new(2)),
        "the click carries the stable id, not only the display name"
    );
    assert_eq!(rows[1].pane, Some(0), "and the pane that wants the human");
    assert_eq!(
        rows[1].resource,
        Some(ResourceId::local(10)),
        "and the stable resource a click must attach to"
    );
    assert_eq!(rows[0].name, "codex");

    f.agents.get_mut(&ResourceId::local(10)).unwrap().state = AgentMetaState::Done;
    let done = needs_you_queue(vec![local_row("codex", AgentMetaState::Idle)], &f.inputs());
    assert_eq!(
        done.iter()
            .map(|e| (&e.name, e.window, e.pane))
            .collect::<Vec<_>>(),
        rows.iter()
            .map(|e| (&e.name, e.window, e.pane))
            .collect::<Vec<_>>()
    );
}

/// A pane with no record and no ask is a shell, not an agent. The queue
/// lists agents — otherwise every idle prompt on the server competes with
/// a blocked one for the strip.
#[test]
fn plain_shells_on_a_peer_do_not_enter_the_queue() {
    let f = fixture();
    let rows = needs_you_queue(Vec::new(), &f.inputs());
    assert!(rows.is_empty(), "{rows:?}");
}

/// An ADR-0035 ask alone is enough, even with no record: a peer agent
/// that asked for a human IS blocked on one, and it is the single most
/// important row the strip can show.
#[test]
fn a_peer_ask_alone_puts_a_row_on_the_queue() {
    let mut f = fixture();
    f.attention.insert(ResourceId::local(11));

    let rows = needs_you_queue(Vec::new(), &f.inputs());
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].attention);
    assert_eq!(rows[0].session.as_deref(), Some("peer"));
    assert_eq!(rows[0].session_id, Some(SessionId::new(2)));
    assert_eq!(rows[0].name, "unnamed agent", "no question known yet");

    // Once the ask's question is known, the row says what it asks.
    f.questions.insert(
        ResourceId::local(11),
        "Deploy the branch to staging?".to_owned(),
    );
    let rows = needs_you_queue(Vec::new(), &f.inputs());
    assert_eq!(rows[0].name, "Deploy the branch to staging?");
}

#[test]
fn the_roster_rolls_a_peer_session_into_one_histogram() {
    let mut f = fixture();
    f.agents.insert(
        ResourceId::local(10),
        record("claude", AgentMetaState::Blocked),
    );
    f.agents.insert(
        ResourceId::local(11),
        record("codex", AgentMetaState::Working),
    );

    let roster = session_roster(&f.inputs(), &[]);
    assert_eq!(
        roster.len(),
        2,
        "current and peer sessions appear: {roster:?}"
    );
    assert!(roster[0].active);
    assert_eq!(roster[0].host, "mini");
    let peer = &roster[1];
    assert_eq!(peer.name, "peer");
    assert_eq!(peer.id, Some(SessionId::new(2)));
    assert_eq!(peer.blocked, 1);
    assert_eq!(peer.working, 1);
    assert_eq!(peer.total(), 2);
    assert_eq!(
        peer.top_rank(),
        attention_rank(AgentMetaState::Blocked, false, false),
        "the session takes its worst pane's rung"
    );
}

#[test]
fn a_reviewed_peer_done_is_settled_not_unvisited() {
    let mut f = fixture();
    let done = ResourceId::local(10);
    f.agents
        .insert(done.clone(), record("claude", AgentMetaState::Done));
    f.review
        .observe_record(&done, f.agents.get(&done), Some(&done));

    let rows = needs_you_queue(Vec::new(), &f.inputs());
    assert_eq!(rows.len(), 1);
    assert!(rows[0].seen, "the peer row must keep the reviewed bit");
    let roster = session_roster(&f.inputs(), &[]);
    let peer = &roster[1];
    assert_eq!(peer.done_unvisited, 0);
    assert_eq!(peer.settled, 1);
}

/// A satellite's panes are unknowable here, so its row says `unknown`,
/// never a calm-looking `blocked: 0`.
#[test]
fn a_satellite_session_reports_unknown_not_zero() {
    let mut f = fixture();
    let sat = ResourceId::satellite("prod-3", 1);
    f.layouts
        .insert(SessionId::new(2), ArrangementDoc::single(sat.clone()));
    // Even a record cached from somewhere must not promote it.
    f.agents
        .insert(sat, record("claude", AgentMetaState::Blocked));

    let roster = session_roster(&f.inputs(), &[]);
    let peer = &roster[1];
    assert!(
        !peer.satellite,
        "a remote pane does not change its containing session's host"
    );
    assert_eq!(peer.host, "mini");
    assert_eq!(peer.unknown, 1);
    assert_eq!(peer.blocked, 0);
    assert_eq!(
        peer.top_rank(),
        attention_rank(AgentMetaState::Unknown, false, true),
        "an unknowable session sits on the bottom rung, not a calm one"
    );
}

/// A session with no cached layout still gets a row: "this space exists"
/// is the roster's job. Counts come from the server graph until a TUI
/// layout lands; an empty graph still reads as "nothing known".
#[test]
fn a_peer_with_no_cached_layout_still_gets_a_row() {
    let mut f = fixture();
    f.layouts.clear();

    let roster = session_roster(&f.inputs(), &[]);
    assert_eq!(roster.len(), 2);
    assert_eq!(roster[1].name, "peer");
    assert_eq!(roster[1].total(), 2);
    assert_eq!(roster[1].unknown, 2);

    f.windows.clear();
    f.resources.clear();
    let empty = session_roster(&f.inputs(), &[]);
    assert_eq!(empty[1].name, "peer");
    assert_eq!(empty[1].total(), 0);
}

/// A resource that names its session (an `ORGANIZATION` server) is
/// joined and named without the legacy window: the synthesized window's
/// name and index never reach the row.
#[test]
fn session_facet_rows_ignore_the_synthesized_window() {
    let mut f = fixture();
    f.layouts.clear();
    f.windows = vec![graph_window(9, 10, 3, "window-0", ResourceId::local(10))];
    f.resources = vec![
        graph_resource(ResourceId::local(11), 10).with_session(Some(SessionId::new(2))),
        graph_resource(ResourceId::local(10), 10).with_session(Some(SessionId::new(2))),
    ];
    for id in [10, 11] {
        f.agents.insert(
            ResourceId::local(id),
            record(&format!("agent{id}"), AgentMetaState::Idle),
        );
    }
    let rows = needs_you_queue(Vec::new(), &f.inputs());
    assert_eq!(
        rows.iter()
            .map(|row| (
                row.resource.clone(),
                row.window,
                row.window_name.as_str(),
                row.session_id
            ))
            .collect::<Vec<_>>(),
        vec![
            (Some(ResourceId::local(10)), 0, "1", Some(SessionId::new(2))),
            (Some(ResourceId::local(11)), 0, "1", Some(SessionId::new(2))),
        ]
    );
}

/// Two terminals in one unvisited session appear once each, in window
/// then `ResourceId` order, and stay the same rows after a TUI layout
/// lands.
#[test]
fn inventory_rows_are_stable_across_layout_persist() {
    let mut f = fixture();
    f.layouts.clear();
    f.agents.insert(
        ResourceId::local(11),
        record("builder", AgentMetaState::Working),
    );
    f.agents.insert(
        ResourceId::local(10),
        record("reviewer", AgentMetaState::Idle),
    );

    let before = needs_you_queue(Vec::new(), &f.inputs());
    assert_eq!(
        before
            .iter()
            .map(|row| (row.name.as_str(), row.resource.clone(), row.pane))
            .collect::<Vec<_>>(),
        vec![
            ("reviewer", Some(ResourceId::local(10)), None),
            ("builder", Some(ResourceId::local(11)), None),
        ]
    );

    let mut ws = ArrangementDoc::single(ResourceId::local(10));
    ws.add_group("two".to_owned(), ResourceId::local(11));
    f.layouts.insert(SessionId::new(2), ws);
    let after = needs_you_queue(Vec::new(), &f.inputs());
    assert_eq!(after.len(), 2, "{after:?}");
    assert_eq!(after[0].resource, Some(ResourceId::local(10)));
    assert_eq!(after[1].resource, Some(ResourceId::local(11)));
    assert_eq!(after[0].name, "reviewer");
    assert_eq!(after[1].name, "builder");
    assert_eq!(after[0].pane, Some(0));
    assert_eq!(after[1].pane, Some(0));
    let ids = foreign_terminal_ids(&f.inputs());
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&ResourceId::local(10)));
    assert!(ids.contains(&ResourceId::local(11)));
}

#[test]
fn same_named_sessions_keep_host_qualified_targets() {
    use phux_protocol::wire::info::HostSessionInfo;
    let f = fixture();
    let hosts = vec![
        HostInventory::reachable(
            "devbox".into(),
            vec![
                HostSessionInfo::new(SessionId::new(1), "here")
                    .with_window_count(2)
                    .with_pane_count(3),
            ],
        ),
        HostInventory::unreachable("offline".into(), "link down"),
    ];
    let mut inputs = f.inputs();
    inputs.hosts = &hosts;
    let roster = session_roster(&inputs, &[]);
    assert_eq!(
        (&roster[0].name, &roster[0].host),
        (&"here".to_owned(), &"mini".to_owned())
    );
    assert!(roster[0].route_host.is_none());
    assert_eq!(roster[2].name, "here");
    assert_eq!(roster[2].host, "devbox");
    assert_eq!(roster[2].route_host.as_deref(), Some("devbox"));
    assert_eq!(roster[2].unknown, 3);
    assert!(roster[2].selectable);
    assert_eq!(roster[3].host, "offline");
    assert!(!roster[3].selectable);
    inputs.serving_host = None;
    assert_eq!(session_roster(&inputs, &[])[0].host, "this server");
}

/// Satellite terminals list by agent name, then host, and an
/// already-open leaf is left to the workspace rows.
#[test]
fn satellite_agents_group_by_name_then_host() {
    let mut f = fixture();
    let edge = ResourceId::satellite("edge", 9);
    let gpu = ResourceId::satellite("gpubox", 4);
    let open = ResourceId::satellite("gpubox", 1);
    f.resources.push(graph_resource(edge.clone(), 0));
    f.resources.push(graph_resource(gpu.clone(), 0));
    f.resources.push(graph_resource(open.clone(), 0));
    f.agents
        .insert(edge.clone(), record("reviewer", AgentMetaState::Blocked));
    f.agents
        .insert(gpu.clone(), record("reviewer", AgentMetaState::Working));
    f.agents
        .insert(open.clone(), record("reviewer", AgentMetaState::Idle));
    f.attention.insert(edge.clone());

    let local = needs_you_queue(
        vec![local_row("codex", AgentMetaState::Working)],
        &f.inputs(),
    );
    let rows = satellite_agent_rows(&f.inputs(), &HashSet::from([open.clone()]));
    assert_eq!(local[0].name, "codex", "local rows stay first and unmoved");
    assert_eq!(rows.len(), 2, "the open satellite pane is not listed twice");
    assert_eq!(rows[0].name, "reviewer");
    assert_eq!(rows[0].host.as_deref(), Some("edge"));
    assert!(rows[0].attention);
    assert_eq!(rows[0].resource.as_ref(), Some(&edge));
    assert_eq!(rows[1].host.as_deref(), Some("gpubox"));
    assert_eq!(rows[1].state, AgentMetaState::Working);
    let ids = foreign_terminal_ids(&f.inputs());
    assert!(ids.contains(&edge) && ids.contains(&gpu) && ids.contains(&open));
}
