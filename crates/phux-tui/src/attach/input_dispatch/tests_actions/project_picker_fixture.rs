//! The mixed session picker the project tests read.

use super::*;

/// Tagged and untagged rows for one attached host, a satellite, and another
/// machine. `web` (id 2) is focused. Two sessions share the name `api`.
pub(super) fn mixed_project_picker(with_tags: bool) -> Vec<crate::render::overlay::SelectItem> {
    use phux_protocol::wire::frame::SessionLifetime;
    use phux_protocol::wire::info::ResourceInfo;

    let sessions = vec![
        sinfo(1, "api")
            .with_lifetime(Some(SessionLifetime::Persistent))
            .with_attached_client_count(2),
        sinfo(2, "web"),
        sinfo(4, "api"),
        sinfo(3, "notes"),
        sinfo(5, "zeta"),
    ];
    let terminal = |id, session| {
        ResourceInfo::new(
            ResourceId::local(id),
            phux_protocol::ids::WindowId::new(1),
            80,
            24,
        )
        .with_session(Some(SessionId::new(session)))
    };
    let resources = vec![terminal(1, 1), terminal(2, 3), terminal(3, 3)];
    let hosts = host_fixture();
    let machines = machine_fixture();
    let origin = crate::attach::hosts::AttachOrigin::Local;
    let workspace = ArrangementDoc::single(tid(1));
    let foreign_layouts = HashMap::new();
    let foreign_agents = HashMap::new();
    let foreign_attention = std::collections::HashSet::new();
    let foreign_questions = HashMap::new();
    let review = crate::attach::review::ReviewIndex::default();
    let tags = if with_tags {
        HashMap::from([
            (SessionId::new(1), "phux".to_owned()),
            (SessionId::new(2), "phux".to_owned()),
            (SessionId::new(5), "aaa".to_owned()),
        ])
    } else {
        HashMap::new()
    };
    let peers = crate::attach::sidebar_zones::PeerInputs {
        serving_host: None,
        origin: Some(&origin),
        remote_hosts: &machines,
        hosts: &hosts,
        sessions: &sessions,
        focused_session: Some(SessionId::new(2)),
        windows: &[],
        resources: &resources,
        foreign_layouts: &foreign_layouts,
        foreign_agents: &foreign_agents,
        foreign_attention: &foreign_attention,
        foreign_questions: &foreign_questions,
        project_tags: &tags,
        session_order: &[],
        collapsed_projects: &std::collections::BTreeSet::new(),
        review: &review,
    };
    session_picker_rows(&peers, &workspace)
}
