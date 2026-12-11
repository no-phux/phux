//! The full session listing: per-host groups, satellite panes, agent
//! sessions nested under their pane, and the JSON document.

use std::process::ExitCode;

use phux_client::glance::{self, Sources};
use phux_client::org::OrgInventory;
use phux_client::resource;
use phux_client::selector::format_terminal_id;
use phux_client::state::StateView;
use phux_core::activation::SessionLifetime;
use phux_core::session_list::{ExecCounts, PaneJson, SessionJson, SessionListJson};

use phux_protocol::wire::info::{HostInventory, HostSessionInfo, SessionInfo, SessionSnapshot};

use crate::human::{Row, Table, name_cell};

/// Header for this host's group in the host-grouped listing.
pub(crate) const LOCAL_HOST_LABEL: &str = "This host";

/// The `phux ls -l` columns. Counts sit right; a column empty in every row
/// (no attached client, no organization records) is left out.
pub(crate) fn detail_table() -> Table {
    Table::new(&["SESSION", "PANES", "TABS", "LIFETIME", "CLIENTS", "KEY"])
        .right(2)
        .right(4)
}

/// This host's name-sorted session rows with their nested agent-session
/// and resume lines. With organization records, each session row ends in
/// its key, the shortest prefix no other record shares, so `phux rm ^ab12cd`
/// can address it.
pub(super) fn local_session_rows(
    snapshot: &SessionSnapshot,
    organization: Option<&OrgInventory>,
    resumes: &std::collections::BTreeMap<String, crate::commands::program_resume::ResumeLine>,
) -> Vec<Row> {
    let mut sessions: Vec<_> = snapshot.sessions.iter().collect();
    sessions.sort_by(|a, b| a.name.cmp(&b.name));
    let names = organization.map(phux_client::org::KeyNames::of_inventory);
    let sources = Sources {
        snapshot,
        organization,
        agents: &std::collections::HashMap::new(),
    };
    let mut rows: Vec<Row> = Vec::new();
    for session in sessions {
        let row = phux_client::session_list::session_json(snapshot, organization, session);
        let key = organization
            .and_then(|inventory| inventory.session_by_live(session.id))
            .zip(names.as_ref())
            .map(|(record, names)| names.display(*record.key.as_bytes()));
        rows.push(Row::Cells(detail_cells(&row, key.as_deref())));
        rows.extend(pane_rows(sources, session, names.as_ref()));
        rows.extend(resume_rows(organization, session, resumes));
    }
    rows
}

/// Escaped OSC 7577 commands for panes in `session`.
fn resume_rows(
    organization: Option<&OrgInventory>,
    session: &SessionInfo,
    resumes: &std::collections::BTreeMap<String, crate::commands::program_resume::ResumeLine>,
) -> Vec<Row> {
    let Some(inventory) = organization else {
        return Vec::new();
    };
    let Some(record) = inventory.session_by_live(session.id) else {
        return Vec::new();
    };
    let names = phux_client::org::KeyNames::of_inventory(inventory);
    inventory
        .resources
        .iter()
        .filter(|resource| resource.session == record.key)
        .filter_map(|resource| {
            let line = resumes.get(&resource.key.to_string())?;
            Some(
                Row::line(format!(
                    "{}  {}",
                    names.display(*resource.key.as_bytes()),
                    line.display()
                ))
                .indented(1),
            )
        })
        .collect()
}

/// The host-grouped listing: a [`LOCAL_HOST_LABEL`] heading over this
/// host's sessions, then one heading per satellite with its sessions
/// beneath. An unreachable satellite keeps its heading, marked, instead of
/// vanishing.
pub(super) fn host_grouped_rows(
    snapshot: &SessionSnapshot,
    local: Vec<Row>,
    satellite: impl Fn(&HostInventory) -> Vec<Row>,
) -> Vec<Row> {
    let mut rows = vec![Row::line(LOCAL_HOST_LABEL)];
    if local.is_empty() {
        rows.push(Row::line("(no sessions)").indented(1));
    }
    rows.extend(local.into_iter().map(|row| row.indented(1)));
    for host in snapshot.hosts() {
        rows.extend(satellite(host));
    }
    rows
}

/// One satellite's group: its heading, its name-sorted sessions, then that
/// satellite's panes as the `host/@N` selectors every pane verb accepts
/// through the hub, kept under the host they live on.
pub(super) fn satellite_host_rows(snapshot: &SessionSnapshot, host: &HostInventory) -> Vec<Row> {
    if !host.is_reachable() {
        // The diagnostic itself goes to stderr with the partial-view
        // warning; the listing only marks the host.
        return vec![Row::line(format!("{} (unreachable)", host.host))];
    }
    let mut rows = vec![Row::line(host.host.to_string())];
    if host.sessions.is_empty() {
        rows.push(Row::line("(no sessions)").indented(1));
    }
    let mut sessions: Vec<_> = host.sessions.iter().collect();
    sessions.sort_by(|a, b| a.name.cmp(&b.name));
    for session in sessions {
        rows.push(Row::Cells(host_session_cells(session)).indented(1));
        rows.extend(
            session
                .members
                .iter()
                .filter(|id| resource::find(snapshot, id).is_some_and(resource::is_terminal))
                .map(|id| Row::line(format_terminal_id(id)).indented(2)),
        );
    }
    rows.extend(
        satellite_pane_rows(snapshot, &host.host)
            .into_iter()
            .map(|row| row.indented(1)),
    );
    rows
}

/// `host/@N  satellite pane` for each of one satellite's panes that no
/// listed session claims (#2051), in snapshot order. A claimed pane is
/// already counted on its session's row.
pub(super) fn satellite_pane_rows(
    snapshot: &SessionSnapshot,
    host: &phux_protocol::ids::SatelliteHost,
) -> Vec<Row> {
    resource::terminals(snapshot)
        .filter(|pane| pane.id.host().is_some_and(|h| h == host))
        .filter(|pane| snapshot.host_session_of(&pane.id).is_none())
        .map(|pane| satellite_pane_row(&pane.id))
        .collect()
}

fn satellite_pane_row(id: &phux_protocol::ids::ResourceId) -> Row {
    Row::line(format!(
        "{}  satellite pane",
        phux_client::selector::format_terminal_id(id)
    ))
}

/// One satellite session's cells in the [`detail_table`] columns: its pane
/// and tab counts and attached clients, which is all a hub knows about a
/// session it does not own.
pub(super) fn host_session_cells(s: &HostSessionInfo) -> Vec<String> {
    vec![
        name_cell(&s.name),
        s.pane_count.to_string(),
        s.window_count.to_string(),
        String::new(),
        clients_cell(s.attached_client_count),
        String::new(),
    ]
}

/// The pre-host-inventory listing: this host's sessions, then satellite
/// panes that cannot be joined to hub-local sessions.
pub(super) fn flat_session_rows(snapshot: &SessionSnapshot, local: Vec<Row>) -> Vec<Row> {
    let mut rows = local;
    for pane in resource::terminals(snapshot) {
        if pane.id.host().is_some() && snapshot.host_session_of(&pane.id).is_none() {
            rows.push(satellite_pane_row(&pane.id));
        }
    }
    rows
}

/// Every pane under its session, with agent sessions one level deeper.
fn pane_rows(
    sources: Sources<'_>,
    session: &SessionInfo,
    names: Option<&phux_client::org::KeyNames>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for pane in glance::members(sources, session) {
        let address = match (pane.id(), pane.key.zip(names)) {
            (Some(id), _) => format_terminal_id(id),
            (None, Some((key, names))) => names.display(*key.as_bytes()),
            (None, None) => pane.selector(),
        };
        rows.push(Row::line(address).indented(1));
        if let Some(id) = &pane.live {
            rows.extend(resource::children_of(sources.snapshot, id).map(agent_session_row));
        }
    }
    rows
}

fn agent_session_row(child: &phux_protocol::wire::info::ResourceInfo) -> Row {
    let facet = child.agent.as_ref();
    let provider = facet.map_or("agent session", |facet| facet.provider.as_str());
    let state = facet.map_or("unknown", |facet| facet.state.as_str());
    Row::line(format!(
        "{}  agent session {provider} ({state})",
        format_terminal_id(&child.id)
    ))
    .indented(2)
}

/// One session's [`detail_table`] cells from its [`SessionJson`] row: pane
/// count with the panes' execution states, tab count, lifetime, attached
/// clients, and key.
pub(crate) fn detail_cells(row: &SessionJson, key: Option<&str>) -> Vec<String> {
    vec![
        name_cell(&row.name),
        panes_summary(row),
        row.windows.to_string(),
        lifetime_label(row.lifetime).to_owned(),
        clients_cell(row.attached_clients),
        key.unwrap_or_default().to_owned(),
    ]
}

/// `3 (2 running, 1 completed)`, or `empty` for a session with no panes,
/// so a persistent session kept after its last process explains itself.
pub(crate) fn panes_summary(row: &SessionJson) -> String {
    if row.members == 0 && (row.lifetime.is_some() || row.empty) {
        return "empty".to_owned();
    }
    let states = exec_summary(&row.exec);
    if states.is_empty() {
        row.members.to_string()
    } else {
        format!("{} ({states})", row.members)
    }
}

/// `persistent`, `ephemeral`, or blank when the server reports none.
pub(crate) const fn lifetime_label(lifetime: Option<SessionLifetime>) -> &'static str {
    match lifetime {
        Some(SessionLifetime::Persistent) => "persistent",
        Some(SessionLifetime::Ephemeral) => "ephemeral",
        None => "",
    }
}

/// The non-zero execution counts, most active first:
/// `2 running, 1 completed, 1 lost`.
pub(super) fn exec_summary(exec: &ExecCounts) -> String {
    [
        (exec.starting, "starting"),
        (exec.running, "running"),
        (exec.stopping, "stopping"),
        (exec.completed, "completed"),
        (exec.failed, "failed"),
        (exec.lost, "lost"),
        (exec.abandoned, "abandoned"),
        (exec.dormant, "not started"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, label)| format!("{n} {label}"))
    .collect::<Vec<_>>()
    .join(", ")
}

pub(super) fn plural32(n: u32, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// The CLIENTS cell: the attached-client count, blank at zero so the
/// column disappears when nobody is attached.
pub(crate) fn clients_cell(clients: u16) -> String {
    if clients == 0 {
        String::new()
    } else {
        clients.to_string()
    }
}

/// Emit the session list as the stable [`SessionListJson`] contract, built
/// by [`phux_client::session_list::view_document`] — the one builder the MCP
/// `phux_ls` tool also returns, so the two surfaces cannot drift.
pub(super) fn print_sessions_json(
    view: &StateView,
    depth: &super::Depth,
    mut processes: super::Processes,
) -> ExitCode {
    let mut list = phux_client::session_list::view_document(view);
    for row in &mut list.resources {
        row.process = processes.remove(&row.id);
    }
    let snapshot = view.snapshot();
    if let Some(name) = &depth.session {
        let Some(session) = snapshot.sessions.iter().find(|s| &s.name == name) else {
            return super::session_view::no_such_session(name, true);
        };
        scope_session(&mut list, snapshot, session);
    }
    if depth.detail || depth.session.is_some() {
        let sources = Sources {
            snapshot,
            organization: view.organization(),
            agents: &std::collections::HashMap::new(),
        };
        for row in &mut list.sessions {
            if let Some(session) = snapshot.sessions.iter().find(|s| s.name == row.name) {
                row.panes = Some(
                    glance::members(sources, session)
                        .into_iter()
                        .map(|pane| PaneJson {
                            id: pane.id().map(format_terminal_id),
                            key: pane.key.map(|key| key.to_string()),
                            status: pane.status,
                            title: pane.title,
                            cwd: pane.cwd,
                        })
                        .collect(),
                );
            }
        }
    }
    crate::output::json(&list)
}

fn scope_session(list: &mut SessionListJson, snapshot: &SessionSnapshot, session: &SessionInfo) {
    let ids: std::collections::HashSet<String> = resource::in_session(snapshot, session.id)
        .map(|info| format_terminal_id(&info.id))
        .collect();
    list.sessions.retain(|row| row.name == session.name);
    list.terminals.retain(|id| ids.contains(id));
    list.resources.retain(|row| ids.contains(&row.id));
    list.hosts.retain(|host| host.local);
    for host in &mut list.hosts {
        host.sessions.retain(|row| row.id == session.id.get());
    }
    list.hosts_complete = false;
}
