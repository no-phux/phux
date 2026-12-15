//! Unit tests for the host-grouped and flat session listings.

use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};
use phux_protocol::{ResourceId, SessionId, WindowId};

use crate::human::Row;

use super::lines::detail_cells;
use super::session_lines;

#[test]
fn resume_line_follows_only_its_session_with_the_inventory_prefix() {
    use phux_protocol::wire::frame::SessionLifetime;
    let mut fixture = phux_client::testkit::OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    let pane = fixture.shell(work);
    fixture.session("other", SessionLifetime::Persistent);
    let inventory = fixture.inventory();
    let address = phux_client::org::KeyNames::of_inventory(&inventory).display(*pane.as_bytes());
    let line = crate::commands::program_resume::ResumeLine {
        command: "echo hello".into(),
        trusted: true,
        tried: false,
    };
    let resumes = [(pane.to_string(), line)].into();
    let rows = session_lines(&fixture.snapshot(), Some(&inventory), &resumes);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[4], format!("  {address}  resume: echo hello"));
}

/// `rows` as compact text for assertions on content rather than layout: a
/// cell row's cells joined by ` | ` with trailing blanks dropped, a free
/// line as is. The layout itself is pinned by [`crate::human`]'s tests and
/// the rendered listings below.
pub(super) fn flat(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            Row::Cells(cells) => {
                let end = cells
                    .iter()
                    .rposition(|c| !c.is_empty())
                    .map_or(0, |i| i + 1);
                cells[..end].join(" | ")
            }
            Row::Line(text) => text.clone(),
        })
        .collect()
}

/// `phux ls --all` with no local server said "unreachable: attach loop
/// io error: No such file or directory (os error 2)".
#[test]
fn a_host_with_no_server_is_named_so() {
    use phux_client::attach::AttachError;
    for kind in [
        std::io::ErrorKind::NotFound,
        std::io::ErrorKind::ConnectionRefused,
    ] {
        let err = AttachError::Io(std::io::Error::from(kind));
        assert_eq!(
            super::all_hosts::unreachable_reason(&err),
            "no server running"
        );
    }
    assert_eq!(
        super::all_hosts::unreachable_reason(&AttachError::Refused("no".to_owned())),
        AttachError::Refused("no".to_owned()).to_string()
    );
}

#[test]
fn all_hosts_listing_groups_by_machine_and_keeps_a_down_host() {
    use phux_core::activation::SessionLifetime;
    use phux_core::host_list::{HostJson, HostKind, HostListJson};
    use phux_core::session_list::{ExecCounts, SessionJson};
    let session = |name: &str, clients| SessionJson {
        name: name.to_owned(),
        windows: 2,
        attached: clients > 0,
        attached_clients: clients,
        keep_empty: true,
        empty: false,
        lifetime: Some(SessionLifetime::Persistent),
        members: 2,
        exec: ExecCounts {
            running: 2,
            ..ExecCounts::default()
        },
        project: None,
        project_link: None,
        ..Default::default()
    };
    let doc = HostListJson::new(vec![
        HostJson {
            name: "local".to_owned(),
            label: "laptop".to_owned(),
            kind: HostKind::Local,
            endpoint: None,
            reachable: true,
            error: None,
            sessions: vec![session("work", 1)],
        },
        HostJson {
            name: "mini".to_owned(),
            label: "mini".to_owned(),
            kind: HostKind::Remote,
            endpoint: Some("quic://100.64.0.2:8788".to_owned()),
            reachable: true,
            error: None,
            sessions: Vec::new(),
        },
        HostJson {
            name: "xps".to_owned(),
            label: "xps".to_owned(),
            kind: HostKind::Remote,
            endpoint: Some("quic://100.64.0.3:8788".to_owned()),
            reachable: false,
            error: Some("did not answer within 3s".to_owned()),
            sessions: Vec::new(),
        },
    ]);
    let mut table = super::glance_rows::glance_table();
    table.extend(super::all_hosts::host_list_rows(&doc, true));
    assert_eq!(
        table.lines(),
        [
            "SESSION  STATUS     CLIENTS",
            "laptop (this machine)",
            "  work   2 running        1",
            "mini",
            "  (no sessions)",
            "xps  unreachable: did not answer within 3s",
        ]
    );
}

pub(super) fn session(name: &str, windows: u16, clients: u16) -> SessionInfo {
    SessionInfo::new(SessionId::new(1), name)
        .with_window_count(windows)
        .with_attached_client_count(clients)
}

/// A session row ends in its key, so the listed prefix is what
/// `phux rm ^ab12cd` takes; a server without records leaves the column
/// out, as it does the client count when nobody is attached.
#[test]
fn a_session_row_ends_in_its_key_and_blank_columns_drop() {
    let row = phux_core::session_list::SessionJson {
        name: "work".to_owned(),
        windows: 1,
        members: 1,
        exec: phux_core::session_list::ExecCounts {
            running: 1,
            ..Default::default()
        },
        lifetime: Some(phux_core::activation::SessionLifetime::Persistent),
        ..Default::default()
    };
    let mut table = super::lines::detail_table();
    table.extend([Row::Cells(detail_cells(&row, Some("^ab12cd")))]);
    assert_eq!(
        table.lines(),
        [
            "SESSION  PANES          TABS  LIFETIME    KEY",
            "work     1 (1 running)     1  persistent  ^ab12cd",
        ]
    );
    let mut table = super::lines::detail_table();
    table.extend([Row::Cells(detail_cells(&row, None))]);
    assert_eq!(
        table.lines(),
        [
            "SESSION  PANES          TABS  LIFETIME",
            "work     1 (1 running)     1  persistent",
        ]
    );
}

/// A name with a space is quoted, so it cannot read as two columns.
#[test]
fn a_session_name_with_a_space_is_unambiguous() {
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::new(1))
        .with_sessions(vec![session("my work", 1, 2)]);
    assert_eq!(
        session_lines(&snapshot, None, &std::collections::BTreeMap::new()),
        [
            "SESSION    PANES  TABS  CLIENTS",
            "'my work'  0         1        2",
        ]
    );
}

#[test]
fn rows_show_lifetime_panes_and_execution_states() {
    use phux_core::activation::SessionLifetime;
    use phux_core::session_list::{ExecCounts, SessionJson};
    let row = |name: &str, lifetime, members, exec, windows| SessionJson {
        name: name.to_owned(),
        windows,
        attached: false,
        attached_clients: 0,
        keep_empty: lifetime == Some(SessionLifetime::Persistent),
        empty: members == 0,
        lifetime,
        members,
        exec,
        project: None,
        project_link: None,
        ..Default::default()
    };
    let cells = |row: SessionJson| flat(&[Row::Cells(detail_cells(&row, None))]).remove(0);
    assert_eq!(
        cells(row(
            "parked",
            Some(SessionLifetime::Persistent),
            0,
            ExecCounts::default(),
            0
        )),
        "parked | empty | 0 | persistent"
    );
    assert_eq!(
        cells(row(
            "work",
            Some(SessionLifetime::Ephemeral),
            4,
            ExecCounts {
                running: 2,
                completed: 1,
                lost: 1,
                ..ExecCounts::default()
            },
            2
        )),
        "work | 4 (2 running, 1 completed, 1 lost) | 2 | ephemeral"
    );
    assert_eq!(
        cells(row(
            "old",
            None,
            1,
            ExecCounts {
                running: 1,
                ..ExecCounts::default()
            },
            1
        )),
        "old | 1 (1 running) | 1",
        "a server that reports no lifetime gets none printed"
    );
}

/// An agent session nests under its pane, and every pane has a row.
#[test]
fn agent_sessions_nest_under_their_pane() {
    use phux_protocol::ids::ResourceKind;
    use phux_protocol::wire::info::{AgentFacet, ResourceInfo, WindowInfo};

    let work = SessionId::new(1);
    let window = WindowId::new(10);
    let snapshot = SessionSnapshot::new(work, window, ResourceId::local(7))
        .with_sessions(vec![SessionInfo::new(work, "work").with_window_count(1)])
        .with_windows(vec![WindowInfo::new(window, work, "shell").with_index(0)])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(7), window, 80, 24),
            ResourceInfo::new(ResourceId::local(8), window, 80, 24),
            ResourceInfo::new(ResourceId::local(9), window, 0, 0)
                .with_kind(ResourceKind::AgentSession)
                .with_parent(Some(ResourceId::local(7)))
                .with_agent(Some(AgentFacet::new("claude", "working"))),
        ]);
    assert_eq!(
        session_lines(&snapshot, None, &std::collections::BTreeMap::new()),
        vec![
            "SESSION  PANES          TABS",
            "work     3 (3 running)     1",
            "  @7",
            "    @9  agent session claude (working)",
            "  @8",
        ]
    );
}

/// A snapshot from a hub: one local session, a live satellite with one
/// session, and one the hub could not reach.
pub(super) fn federated_snapshot() -> SessionSnapshot {
    use phux_protocol::ids::SatelliteHost;
    use phux_protocol::wire::info::{HostInventory, HostSessionInfo};

    let work = SessionId::new(1);
    SessionSnapshot::new(work, WindowId::new(10), ResourceId::local(7))
        .with_sessions(vec![
            SessionInfo::new(work, "work")
                .with_window_count(1)
                .with_active_window(Some(WindowId::new(10))),
        ])
        .with_windows(vec![
            phux_protocol::wire::info::WindowInfo::new(WindowId::new(10), work, "shell")
                .with_active_resource(Some(ResourceId::local(7))),
        ])
        .with_resources(vec![phux_protocol::wire::info::ResourceInfo::new(
            ResourceId::local(7),
            WindowId::new(10),
            80,
            24,
        )])
        .with_hosts(vec![
            HostInventory::reachable(
                SatelliteHost::new("edge"),
                vec![
                    HostSessionInfo::new(SessionId::new(1), "build")
                        .with_window_count(2)
                        .with_pane_count(3)
                        .with_attached_client_count(1)
                        .with_active_resource(Some(ResourceId::satellite(
                            SatelliteHost::new("edge"),
                            9,
                        ))),
                ],
            ),
            HostInventory::unreachable(SatelliteHost::new("down"), "link is down"),
        ])
}

#[test]
fn grouped_listing_keeps_satellite_terminal_selectors() {
    use phux_protocol::ids::SatelliteHost;

    let mut snapshot = federated_snapshot();
    snapshot
        .resources
        .push(phux_protocol::wire::info::ResourceInfo::new(
            ResourceId::satellite(SatelliteHost::new("edge"), 9),
            WindowId::new(3),
            80,
            24,
        ));
    assert_eq!(
        session_lines(&snapshot, None, &std::collections::BTreeMap::new()),
        vec![
            "SESSION  PANES          TABS  CLIENTS",
            "This host",
            "  work   1 (1 running)     1",
            "    @7",
            "edge",
            "  build  3                 2        1",
            "  edge/@9  satellite pane",
            "down (unreachable)",
        ]
    );
}

/// A claimed satellite pane is listed under its session exactly once.
/// An unclaimed pane is listed under the host.
#[test]
fn claimed_satellite_terminals_are_not_listed_twice() {
    use phux_protocol::ids::SatelliteHost;
    use phux_protocol::wire::info::{HostInventory, HostSessionInfo, ResourceInfo};

    let edge = SatelliteHost::new("edge");
    let pane = |id| {
        ResourceInfo::new(
            ResourceId::satellite(edge.clone(), id),
            WindowId::new(0),
            80,
            24,
        )
    };
    let mut snapshot = federated_snapshot();
    snapshot.resources.extend([pane(9), pane(12)]);
    let snapshot = snapshot.with_hosts(vec![HostInventory::reachable(
        edge.clone(),
        vec![
            HostSessionInfo::new(SessionId::new(1), "build")
                .with_window_count(1)
                .with_pane_count(1)
                .with_members(vec![ResourceId::satellite(edge.clone(), 9)]),
        ],
    )]);
    assert_eq!(
        session_lines(&snapshot, None, &std::collections::BTreeMap::new()),
        vec![
            "SESSION  PANES          TABS",
            "This host",
            "  work   1 (1 running)     1",
            "    @7",
            "edge",
            "  build  1                 1",
            "    edge/@9",
            "  edge/@12  satellite pane",
        ]
    );
}

#[test]
fn lines_are_name_sorted() {
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::new(1))
        .with_sessions(vec![session("beta", 1, 0), session("alpha", 1, 0)]);
    let lines = session_lines(&snapshot, None, &std::collections::BTreeMap::new());
    assert_eq!(
        lines,
        vec![
            "SESSION  PANES  TABS",
            "alpha    0         1",
            "beta     0         1",
        ]
    );
}
