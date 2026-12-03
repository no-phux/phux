use super::*;

fn host(name: &str, here: bool) -> Host {
    Host {
        name: name.to_owned(),
        here,
        served: here,
    }
}

fn session(host: usize, name: &str, project: Option<&str>) -> Session {
    Session {
        host,
        key: name.to_owned(),
        name: name.to_owned(),
        project: project.map(|p| Project {
            key: p.to_owned(),
            name: p.to_owned(),
        }),
        linked: false,
        recent: 0,
    }
}

fn leaf(session: usize, state: State) -> Leaf {
    Leaf {
        session,
        state,
        kind: Kind::Terminal,
    }
}

struct World {
    hosts: Vec<Host>,
    sessions: Vec<Session>,
    leaves: Vec<Leaf>,
}

/// Here: `api` (phux project, 2 rows), `web` (phux project, 1 row),
/// `notes` (no project, empty). Remote `mini`: `build` (counted only).
fn world() -> World {
    World {
        hosts: vec![host("here", true), host("mini", false)],
        sessions: vec![
            session(0, "api", Some("phux")),
            session(0, "web", Some("phux")),
            session(0, "notes", None),
            session(1, "build", None),
        ],
        leaves: vec![
            leaf(0, State::Working),
            leaf(0, State::NeedsYou),
            leaf(1, State::Idle),
        ],
    }
}

fn run(world: &World, spec: &ViewSpec, folded: &dyn Fn(&str) -> Option<bool>) -> Vec<Node> {
    outline(&Input {
        spec,
        hosts: &world.hosts,
        sessions: &world.sessions,
        leaves: &world.leaves,
        folded,
        selected: Some(Selected::Leaf(0)),
    })
}

fn none(_: &str) -> Option<bool> {
    None
}

fn group(node: &Node) -> &Group {
    match node {
        Node::Group(group) => group,
        other => panic!("not a group: {other:?}"),
    }
}

/// A compact picture: `level:label[F]{children}`, leaves as `#n`,
/// row-less sessions as `s#n`, a merged session as `=n`.
fn shape(nodes: &[Node]) -> String {
    nodes
        .iter()
        .map(|node| match node {
            Node::Leaf(l) => format!("#{l}"),
            Node::Session(s) => format!("s#{s}"),
            Node::Group(g) => {
                let fold = if g.folded { "F" } else { "" };
                let merged = g.merged.map(|l| format!("={l}")).unwrap_or_default();
                format!(
                    "{}:{}{fold}{merged}{{{}}}",
                    g.level.as_str(),
                    g.label,
                    shape(&g.children)
                )
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_default_view_nests_host_session_and_folds_other_machines() {
    let w = world();
    let nodes = run(&w, &ViewSpec::default(), &none);
    assert_eq!(
        shape(&nodes),
        "host:here{session:api{#0 #1} session:web{#2} session:notes{}} host:miniF{}"
    );
    assert!(!group(&nodes[0]).lone, "two machines tell apart");
    assert_eq!(group(&nodes[0]).needs_you, 1);
    let merging = ViewSpec {
        merge_single: true,
        ..ViewSpec::default()
    };
    assert_eq!(
        shape(&run(&w, &merging, &none)),
        "host:here{session:api{#0 #1} session:web=2{} session:notes{}} host:miniF{}",
        "merge-single draws a one-row session as that row"
    );
}

/// The project level, where a view asks for it.
fn by_project() -> ViewSpec {
    ViewSpec {
        group: vec![Level::Host, Level::Project, Level::Session],
        ..ViewSpec::default()
    }
}

#[test]
fn a_project_level_nests_its_sessions_under_their_project() {
    let w = world();
    assert_eq!(
        shape(&run(&w, &by_project(), &none)),
        "host:here{project:phux{session:api{#0 #1} session:web{#2}} session:notes{}} \
         host:miniF{}"
    );
}

#[test]
fn a_fold_choice_beats_the_view_and_paths_are_stable() {
    let w = world();
    let folded = |path: &str| match path {
        "host:mini" => Some(false),
        "host:here/project:phux" => Some(true),
        _ => None,
    };
    let nodes = run(&w, &by_project(), &folded);
    assert_eq!(
        shape(&nodes),
        "host:here{project:phuxF{} session:notes{}} host:mini{session:build{}}"
    );
    let mut all = Vec::new();
    paths(&nodes, &mut all);
    assert!(all.contains(&"host:mini/session:mini#build".to_owned()));
}

#[test]
fn a_view_without_a_session_level_lists_rows_and_row_less_sessions() {
    let w = world();
    let spec = ViewSpec {
        group: vec![],
        ..ViewSpec::default()
    };
    assert_eq!(shape(&run(&w, &spec, &none)), "#0 #1 #2 s#2 s#3");
}

#[test]
fn attention_groups_by_state_loudest_first_and_drops_quiet_sessions() {
    let w = world();
    let spec = ViewSpec {
        group: vec![Level::State],
        show: Show::Active,
        ..ViewSpec::default()
    };
    assert_eq!(
        shape(&run(&w, &spec, &none)),
        "state:Needs you{#1} state:Working{#0}"
    );
}

#[test]
fn here_only_drops_other_machines_and_a_lone_machine_is_marked() {
    let w = world();
    let spec = ViewSpec {
        hosts: HostScope::Here,
        group: vec![Level::Host, Level::Session],
        ..ViewSpec::default()
    };
    let nodes = run(&w, &spec, &none);
    assert_eq!(nodes.len(), 1);
    assert!(group(&nodes[0]).lone);
}

#[test]
fn order_by_name_and_attention() {
    let w = world();
    let by_name = ViewSpec {
        group: vec![Level::Session],
        hosts: HostScope::Here,
        order: Order::Name,
        merge_single: false,
        ..ViewSpec::default()
    };
    assert_eq!(
        shape(&run(&w, &by_name, &none)),
        "session:api{#0 #1} session:notes{} session:web{#2}"
    );
    let loud = ViewSpec {
        order: Order::Attention,
        ..by_name
    };
    let nodes = run(&w, &loud, &none);
    assert_eq!(group(&nodes[0]).label, "api");
}

#[test]
fn the_selected_group_starts_open_even_when_its_level_folds() {
    let w = world();
    let spec = ViewSpec {
        group: vec![Level::Session],
        fold: vec![Level::Session],
        merge_single: false,
        hosts: HostScope::Here,
        ..ViewSpec::default()
    };
    assert_eq!(
        shape(&run(&w, &spec, &none)),
        "session:api{#0 #1} session:webF{} session:notesF{}"
    );
}

#[test]
fn kinds_filter_rows_and_kind_groups_head_them() {
    let mut w = world();
    w.leaves.push(Leaf {
        session: 2,
        state: State::Idle,
        kind: Kind::Document,
    });
    let spec = ViewSpec {
        group: vec![Level::Kind],
        kinds: vec![Kind::Document],
        ..ViewSpec::default()
    };
    // `api` and `web` lost their rows to the filter and drop; `build` had
    // none and stays reachable.
    assert_eq!(shape(&run(&w, &spec, &none)), "kind:Documents{#3} s#3");
}

#[test]
fn projects_follow_the_project_rule() {
    let a = phux_core::project_identity::SessionProject {
        id: "p1".to_owned(),
        name: "phux".to_owned(),
        checkout: "/src/phux".to_owned(),
        branch: None,
        linked_worktree: false,
        host: None,
    };
    let rows = [
        GroupRow {
            project: Some(&a),
            ..GroupRow::default()
        },
        GroupRow::default(),
        GroupRow {
            project: Some(&a),
            ..GroupRow::default()
        },
    ];
    let got = projects(&rows);
    assert_eq!(got[0].0.as_ref().map(|p| p.name.as_str()), Some("phux"));
    assert!(got[1].0.is_none());
    assert_eq!(got[2].0.as_ref().map(|p| p.key.as_str()), Some("p1"));
}

/// This machine draws no heading to reopen it by, so a fold stored for
/// its name (from when it was another window's remote) never hides it.
#[test]
fn a_served_machine_ignores_a_stored_fold() {
    let w = world();
    let folded = |path: &str| (path == "host:here").then_some(true);
    let nodes = run(&w, &ViewSpec::default(), &folded);
    assert!(!group(&nodes[0]).folded);
    assert!(!group(&nodes[0]).children.is_empty());
}

#[test]
fn a_machine_with_nothing_listed_still_has_a_group_to_open() {
    let mut w = world();
    w.hosts.push(host("idle", false));
    let nodes = run(&w, &ViewSpec::default(), &none);
    assert!(shape(&nodes).ends_with("host:miniF{} host:idleF{}"));
    let open = |path: &str| (path == "host:idle").then_some(false);
    let nodes = run(&w, &ViewSpec::default(), &open);
    assert!(!group(nodes.last().unwrap()).folded);
    // A view that does not lead with machines has no empty machine to show.
    let flat = ViewSpec {
        group: vec![],
        ..ViewSpec::default()
    };
    assert!(!shape(&run(&w, &flat, &none)).contains("idle"));
}

#[test]
fn a_served_satellite_starts_open_and_counts_as_here() {
    let mut w = world();
    w.hosts.push(Host {
        name: "box".to_owned(),
        here: false,
        served: true,
    });
    w.sessions.push(session(2, "relay", None));
    w.leaves.push(leaf(4, State::Working));
    let nodes = run(&w, &ViewSpec::default(), &none);
    let relay = nodes.iter().map(group).find(|g| g.label == "box").unwrap();
    assert!(!relay.folded, "a live satellite is not folded away");
    let here_only = ViewSpec {
        hosts: HostScope::Here,
        ..ViewSpec::default()
    };
    let labels: Vec<_> = run(&w, &here_only, &none)
        .iter()
        .map(|n| group(n).label.clone())
        .collect();
    assert_eq!(labels, ["here", "box"]);
}
