//! Project groups in the session roster.

use super::*;

fn identity(linked: bool, host: &str) -> SessionProject {
    SessionProject {
        id: "github.com/no-phux/phux".to_owned(),
        name: "phux".to_owned(),
        checkout: "/w".to_owned(),
        branch: None,
        linked_worktree: linked,
        host: Some(host.to_owned()),
    }
}

/// Give session `id` an identity the way the snapshot carries it.
fn tag(f: &mut Fixture, id: u32, project: &SessionProject) {
    let session = f
        .sessions
        .iter_mut()
        .find(|s| s.id == SessionId::new(id))
        .expect("fixture session");
    *session = session.clone().with_attrs(project.to_attrs());
}

/// One repository groups across machines. The group leads
/// the roster; a linked worktree packs under the primary checkout on
/// its own machine; ungrouped rows keep their place.
#[test]
fn a_project_groups_its_sessions_across_machines() {
    use phux_core::host_list::HostKind;
    let mut f = fixture();
    f.sessions.push(sinfo(3, "scratch"));
    tag(&mut f, 1, &identity(false, "mini"));
    tag(&mut f, 2, &identity(true, "mini"));
    let origin = crate::attach::hosts::AttachOrigin::Remote("mini".to_owned());
    let mut laptop = machine("local", "laptop", HostKind::Local, true, &["phux", "notes"]);
    laptop.sessions[0].project = Some(identity(false, "laptop"));
    let hosts = vec![laptop];
    let peers = PeerInputs {
        origin: Some(&origin),
        remote_hosts: &hosts,
        ..f.inputs()
    };
    let roster = session_roster(&peers, &[]);
    let rows: Vec<_> = roster
        .iter()
        .map(|r| {
            (
                r.name.as_str(),
                r.host.as_str(),
                r.group.as_ref().map(|g| g.name.as_str()),
                r.linked,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("here", "mini", Some("phux"), false),
            ("peer", "mini", Some("phux"), true),
            ("phux", "laptop", Some("phux"), false),
            ("scratch", "mini", None, false),
            ("notes", "laptop", None, false),
        ]
    );
}

/// A session linked into a project by name joins that project's group,
/// here or elsewhere; a free-text `project` label does not move it.
#[test]
fn a_linked_session_joins_its_project_group_across_machines() {
    use phux_core::host_list::HostKind;
    let mut f = fixture();
    f.sessions.push(sinfo(3, "scratch"));
    let mut here = identity(false, "mini").to_attrs();
    here.push(("project".to_owned(), "phux-checkout".to_owned()));
    let session = f
        .sessions
        .iter_mut()
        .find(|s| s.id == SessionId::new(1))
        .expect("fixture session");
    *session = session.clone().with_attrs(here);
    let peer = f
        .sessions
        .iter_mut()
        .find(|s| s.id == SessionId::new(2))
        .expect("fixture session");
    *peer = peer
        .clone()
        .with_attrs(vec![("project.link".to_owned(), "phux".to_owned())]);
    let origin = crate::attach::hosts::AttachOrigin::Remote("mini".to_owned());
    let mut laptop = machine("local", "laptop", HostKind::Local, true, &["docs", "notes"]);
    laptop.sessions[0].project_link = Some("phux".to_owned());
    let hosts = vec![laptop];
    let peers = PeerInputs {
        origin: Some(&origin),
        remote_hosts: &hosts,
        ..f.inputs()
    };
    let roster = session_roster(&peers, &[]);
    let rows: Vec<_> = roster
        .iter()
        .map(|r| {
            (
                r.name.as_str(),
                r.host.as_str(),
                r.group.as_ref().map(|g| g.name.as_str()),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("here", "mini", Some("phux")),
            ("peer", "mini", Some("phux")),
            ("docs", "laptop", Some("phux")),
            ("scratch", "mini", None),
            ("notes", "laptop", None),
        ]
    );
}

/// A collapsed group keeps its first row, the current session, and a
/// session that needs you, and counts the rest it hides.
#[test]
fn a_collapsed_group_still_shows_what_needs_you() {
    let mut f = fixture();
    f.sessions.push(sinfo(3, "quiet"));
    f.sessions.push(sinfo(4, "loud"));
    for id in 1..=4 {
        tag(&mut f, id, &identity(id == 2, "mini"));
    }
    f.agents.insert(
        ResourceId::local(10),
        record("claude", AgentMetaState::Blocked),
    );
    f.collapsed.insert("github.com/no-phux/phux".to_owned());
    let names = |roster: &[SessionRosterEntry]| -> Vec<String> {
        roster.iter().map(|r| r.name.clone()).collect()
    };
    let mut inputs = f.inputs();
    inputs.focused_session = Some(SessionId::new(4));
    let roster = session_roster(&inputs, &[]);
    assert_eq!(names(&roster), ["here", "peer", "loud"]);
    let group = roster[0].group.as_ref().expect("grouped");
    assert!(group.collapsed);
    assert_eq!(group.hidden, 1, "only `quiet` is hidden");
    assert_eq!(group.needs_you, 1);
}
