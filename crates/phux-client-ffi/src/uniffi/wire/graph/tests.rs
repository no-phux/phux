use super::session_topology;
use phux_client_core::layout::Slot;
use phux_client_core::layout::wire::HandleMap;
use phux_client_runtime::control::{
    AgentSessionDescriptor, PaneDescriptor, SessionDescriptor, Topology,
};
use phux_protocol::ResourceId;
use phux_protocol::ids::{ActivationId, ResourceKey, Revision, SessionKey};
use phux_protocol::wire::frame::{ExecState, SessionLifetime};

fn session_key() -> SessionKey {
    SessionKey::new([3; 16]).unwrap()
}

fn topology() -> Topology {
    Topology {
        sessions: vec![SessionDescriptor {
            id: 1,
            name: "work".to_owned(),
            attached_client_count: 1,
            keep_empty: true,
            created_at_unix_secs: 42,
            key: Some(session_key()),
            touched: None,
            lifetime: Some(SessionLifetime::Persistent),
            revision: Some(Revision::new(5)),
            members: 2,
            arrangement: None,
            awaiting_organization: true,
            project: None,
            project_link: None,
        }],
        resources: Vec::new(),
        panes: vec![PaneDescriptor {
            terminal_id: ResourceId::satellite("box", 4),
            session_id: 1,
            session_name: "work".to_owned(),
            cols: 80,
            rows: 24,
            title: Some("vim".to_owned()),
            cwd: None,
            is_focused: true,
            key: Some(ResourceKey::new([7; 16]).unwrap()),
            revision: Some(Revision::new(9)),
            name: Some("editor".to_owned()),
            activation: Some(ActivationId::new(2)),
            exec: Some(ExecState::Running),
            foreground: None,
            icon: None,
            parent: None,
            unseen: None,
            ports: None,
            password: false,
            sized_by: None,
            recap: None,
        }],
        agent_sessions: vec![AgentSessionDescriptor {
            id: ResourceId::local(8),
            parent: Some(ResourceId::local(7)),
            provider: Some("claude".to_owned()),
            native_id: None,
            state: Some("working".to_owned()),
        }],
        documents: Vec::new(),
        satellite_sessions: Vec::new(),
        reachable_satellites: Vec::new(),
        unreachable_satellites: Vec::new(),
        focused_session: 1,
        focused_pane: ResourceId::local(7),
        authority: None,
        inbox: Some(session_key()),
        handles: HandleMap::new(),
    }
}

#[test]
fn panes_carry_their_session_and_record_context() {
    let graph = session_topology(topology(), None);
    let pane = &graph.panes[0];
    assert_eq!(pane.session_key, Some(session_key().to_string()));
    let activation = pane.activation.as_ref().unwrap();
    assert_eq!((activation.id, activation.state.as_str()), (2, "running"));
    assert!(pane.group_id.is_none(), "no arrangement held");
}

#[test]
fn sessions_keep_lifetime_keys_counts_and_intake() {
    let graph = session_topology(topology(), None);
    let session = &graph.sessions[0];
    assert_eq!(session.attached_client_count, 1);
    assert_eq!(session.member_count, 2);
    assert_eq!(session.lifetime.as_deref(), Some("persistent"));
    assert_eq!(session.revision, Some(5));
    assert!(session.awaiting_organization);
    assert!(session.inbox);
    assert!(session.focused);
    assert_eq!(graph.inbox, Some(session_key().to_string()));
}

/// A pane stacked behind another is in that pane's tab.
#[test]
fn a_stacked_pane_is_placed_in_its_tab() {
    let pane = ResourceId::local;
    let mut doc = super::ArrangementDoc::single(pane(1));
    doc.slots.push(Slot {
        strip: vec![pane(1), pane(2)],
        default: 0,
        shown: 0,
    });
    let index = |id| super::placement(&doc, &pane(id)).map(|placed| placed.index);
    assert_eq!([index(1), index(2), index(3)], [Some(0), Some(0), None]);
}
