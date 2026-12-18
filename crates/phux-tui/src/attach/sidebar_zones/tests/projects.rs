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

/// Give session `id` the attributes carried by the snapshot.
fn set_attrs(f: &mut Fixture, id: u32, attrs: Vec<(String, String)>) {
    let session = f
        .sessions
        .iter_mut()
        .find(|s| s.id == SessionId::new(id))
        .expect("fixture session");
    *session = session.clone().with_attrs(attrs);
}

/// One repository groups across machines. The group leads
/// the roster; a linked worktree packs under the primary checkout on
/// its own machine; ungrouped rows keep their place.
#[test]
fn a_project_groups_its_sessions_across_machines() {
    use phux_core::host_list::HostKind;
    let mut f = fixture();
    f.sessions.push(sinfo(3, "scratch"));
    set_attrs(&mut f, 1, identity(false, "mini").to_attrs());
    set_attrs(&mut f, 2, identity(true, "mini").to_attrs());
    let mut laptop = machine("local", "laptop", HostKind::Local, true, &["phux", "notes"]);
    laptop.sessions[0].project = Some(identity(false, "laptop"));
    let roster = f.mini_roster(&[laptop]);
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
    set_attrs(&mut f, 1, here);
    set_attrs(
        &mut f,
        2,
        vec![("project.link".to_owned(), "phux".to_owned())],
    );
    let mut laptop = machine("local", "laptop", HostKind::Local, true, &["docs", "notes"]);
    laptop.sessions[0].project_link = Some("phux".to_owned());
    let roster = f.mini_roster(&[laptop]);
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
        set_attrs(&mut f, id, identity(id == 2, "mini").to_attrs());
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
