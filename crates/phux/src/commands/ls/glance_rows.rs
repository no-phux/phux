//! The default glance: one line per session (or per collapsed project),
//! naming only counts and exceptions.

use std::collections::HashMap;

use phux_client::glance::{self, SessionGlance, Sources};
use phux_client::resource;
use phux_core::activation::SessionLifetime;
use phux_core::project_identity::SessionProject;
use phux_core::session_list::SessionJson;

use phux_protocol::ids::{SatelliteHost, SessionId};
use phux_protocol::wire::info::{HostInventory, ResourceInfo, SessionSnapshot};

use crate::human::{Row, Table, name_cell};

use super::lines::{
    clients_cell, flat_session_rows, host_grouped_rows, plural32, satellite_host_rows,
};

/// The `phux ls` glance columns.
pub(crate) fn glance_table() -> Table {
    Table::new(&["SESSION", "STATUS", "CLIENTS"]).right(2)
}

/// The default `phux ls` body: one glance row per session, sessions that
/// need you first, collapsed past [`GLANCE_ROWS`] on a terminal
/// ([`collapse`]), grouped by host like the `-l` listing. Intake is left
/// out while it holds nothing.
pub(super) fn glance_rows(sources: Sources<'_>, on_terminal: bool) -> Vec<Row> {
    let rows = glance::sessions(sources)
        .into_iter()
        .map(|(row, _)| row)
        .filter(|row| row.to_organize != Some(0))
        .map(|row| {
            let session = sources
                .snapshot
                .sessions
                .iter()
                .find(|session| session.name == row.name);
            let project = RowProject {
                identity: session.and_then(phux_client::project_identity::of_session),
                link: session
                    .and_then(phux_client::project_identity::link_of_session)
                    .map(str::to_owned),
            };
            (row, project)
        })
        .collect();
    let local = collapse_by_project(rows, on_terminal);
    let snapshot = sources.snapshot;
    if snapshot.hosts().is_empty() {
        let mut rows = local;
        rows.extend(satellite_pane_glance_rows(sources));
        return rows;
    }
    host_grouped_rows(snapshot, local, |host| {
        satellite_glance_rows(sources, host, on_terminal)
    })
}

/// `local` (this host's rows) placed in the listing's host shape: flat,
/// or under [`LOCAL_HOST_LABEL`] beside each satellite's group.
pub(super) fn with_hosts(snapshot: &SessionSnapshot, local: Vec<Row>) -> Vec<Row> {
    if snapshot.hosts().is_empty() {
        return flat_session_rows(snapshot, local);
    }
    host_grouped_rows(snapshot, local, |host| satellite_host_rows(snapshot, host))
}

/// One satellite's glance group: its header, then its sessions under the
/// same rules as this host's ([`collapse`]). Its panes are left to
/// `phux ls -l`.
pub(super) fn satellite_glance_rows(
    sources: Sources<'_>,
    host: &HostInventory,
    on_terminal: bool,
) -> Vec<Row> {
    if !host.is_reachable() {
        return vec![Row::line(format!("{} (unreachable)", host.host))];
    }
    let mut rows = vec![Row::line(host.host.to_string())];
    if host.sessions.is_empty() {
        rows.push(Row::line("(no sessions)").indented(1));
    }
    let mut by_session: HashMap<SessionId, Vec<&ResourceInfo>> = HashMap::new();
    for pane in satellite_terminals(sources.snapshot, &host.host) {
        // A hub before #2051 tags the pane with its satellite-local session
        // instead of listing it among the session's members.
        let session = sources
            .snapshot
            .host_session_of(&pane.id)
            .map(|session| session.id)
            .or(pane.session);
        if let Some(session) = session {
            by_session.entry(session).or_default().push(pane);
        }
    }
    let glances = host
        .sessions
        .iter()
        .map(|session| {
            let terminals = by_session.remove(&session.id).unwrap_or_default();
            let joined = u32::try_from(terminals.len()).unwrap_or(u32::MAX);
            let mut row = glance::terminals_glance(sources, &session.name, terminals);
            // A terminal the satellite did not tag with its session is
            // still in its pane count; it reads as running.
            row.running += u32::from(session.pane_count).saturating_sub(joined);
            row.attached_clients = session.attached_client_count;
            row
        })
        .collect();
    rows.extend(
        collapse(glances, on_terminal)
            .into_iter()
            .map(|row| row.indented(1)),
    );
    rows
}

/// The flat glance's satellite panes, from a hub that does not report
/// which sessions they belong to: one row per satellite, its panes
/// counted (`edge panes  needs you (1 failed), 11 running`).
pub(super) fn satellite_pane_glance_rows(sources: Sources<'_>) -> Vec<Row> {
    let mut hosts: Vec<&SatelliteHost> = Vec::new();
    for pane in resource::terminals(sources.snapshot) {
        if let Some(host) = pane.id.host()
            && !hosts.contains(&host)
        {
            hosts.push(host);
        }
    }
    hosts
        .into_iter()
        .map(|host| {
            let terminals = satellite_terminals(sources.snapshot, host);
            let glance = glance::terminals_glance(sources, "", terminals);
            Row::Cells(vec![
                format!("{host} panes"),
                glance_status(&glance),
                clients_cell(glance.attached_clients),
            ])
        })
        .collect()
}

/// One satellite's panes in the merged snapshot, in snapshot order.
pub(super) fn satellite_terminals<'a>(
    snapshot: &'a SessionSnapshot,
    host: &'a SatelliteHost,
) -> impl Iterator<Item = &'a ResourceInfo> {
    resource::terminals(snapshot).filter(move |pane| pane.id.host() == Some(host))
}

/// How many session lines the glance prints before it collapses the rest
/// into counts.
pub(super) const GLANCE_ROWS: usize = 20;

/// `rows` as glance rows: sessions that need you first, then the rest,
/// each group name-sorted. On a terminal, past [`GLANCE_ROWS`], one line
/// counts what was left out; a quiet session never displaces one that
/// needs you. Piped, every row is kept, so `phux ls | wc -l` and `grep`
/// see every session.
pub(super) fn collapse(rows: Vec<SessionGlance>, on_terminal: bool) -> Vec<Row> {
    collapse_by_project(
        rows.into_iter()
            .map(|row| (row, RowProject::default()))
            .collect(),
        on_terminal,
    )
}

/// What groups one glance row: its repository identity and its
/// explicit project link, which outranks the identity.
#[derive(Debug, Clone, Default)]
pub(super) struct RowProject {
    pub(super) identity: Option<SessionProject>,
    pub(super) link: Option<String>,
}

/// [`collapse`], then the shown rows of one project grouped under a
/// `NAME  project` row: the primary checkout one level in, its linked
/// worktrees two. A project with one shown session stays a plain row.
pub(super) fn collapse_by_project(
    mut rows: Vec<(SessionGlance, RowProject)>,
    on_terminal: bool,
) -> Vec<Row> {
    rows.sort_by(|(a, _), (b, _)| {
        (a.needs_you() == 0)
            .cmp(&(b.needs_you() == 0))
            .then_with(|| a.name.cmp(&b.name))
    });
    let limit = if on_terminal { GLANCE_ROWS } else { rows.len() };
    let shown_len = rows.len().min(limit);
    let (shown, hidden) = rows.split_at(shown_len);
    let mut lines = project_grouped_glance(shown);
    if hidden.is_empty() {
        return lines;
    }
    let loud = hidden.iter().filter(|(row, _)| row.needs_you() > 0).count();
    let quiet = hidden.len() - loud;
    let sessions = |n: usize| if n == 1 { "session" } else { "sessions" };
    let mut counts = Vec::new();
    if loud > 0 {
        let need = if loud == 1 { "needs" } else { "need" };
        counts.push(format!("+{loud} more {} that {need} you", sessions(loud)));
    }
    if quiet > 0 {
        counts.push(format!("+{quiet} quiet {}", sessions(quiet)));
    }
    lines.push(Row::line(format!(
        "{}; `phux ls -l` lists every session",
        counts.join(", ")
    )));
    lines
}

/// Glance rows for `rows` in order, each project of two or more rows under
/// one heading row.
pub(super) fn project_grouped_glance(rows: &[(SessionGlance, RowProject)]) -> Vec<Row> {
    use phux_client::project_groups::{Block, GroupRow, group_rows};
    let group: Vec<GroupRow<'_>> = rows
        .iter()
        .map(|(row, project)| GroupRow {
            project: project.identity.as_ref(),
            link: project.link.as_deref(),
            label: None,
            needs_you: usize::try_from(row.needs_you()).unwrap_or(usize::MAX),
        })
        .collect();
    let mut lines = Vec::new();
    for block in group_rows(&group, 2) {
        match block {
            Block::Single(index) => lines.push(Row::Cells(glance_cells(&rows[index].0))),
            Block::Project(project) => {
                let label = needs_you_count(project.needs_you)
                    .map_or_else(|| "project".to_owned(), |count| format!("project, {count}"));
                lines.push(Row::Cells(vec![name_cell(&project.name), label]));
                for member in project.members {
                    let depth = if member.linked { 2 } else { 1 };
                    lines.push(Row::Cells(glance_cells(&rows[member.index].0)).indented(depth));
                }
            }
        }
    }
    lines
}

/// A project header's count of sessions that need you, in the status
/// vocabulary's plural (`1 needs you`, `2 need you`); `None` for none.
pub(super) fn needs_you_count(count: usize) -> Option<String> {
    if count == 0 {
        return None;
    }
    let count = u64::try_from(count).unwrap_or(u64::MAX);
    phux_design::plural("count.needs_you", count)
}

/// One session's glance cells: its name, [`glance_status`], and attached
/// clients.
pub(super) fn glance_cells(row: &SessionGlance) -> Vec<String> {
    vec![
        name_cell(&row.name),
        glance_status(row),
        clients_cell(row.attached_clients),
    ]
}

/// One session's glance status: what needs you, what runs, and `ephemeral`
/// when the session vanishes with its last pane.
pub(super) fn glance_status(row: &SessionGlance) -> String {
    let needs = attention_parts(row);
    let mut parts = Vec::new();
    if !needs.is_empty() {
        parts.push(format!("needs you ({})", needs.join(", ")));
    }
    match row.to_organize {
        Some(0) => parts.push("Intake".to_owned()),
        Some(n) => parts.push(format!("{n} in Intake")),
        None => {}
    }
    parts.extend(execution_parts(row));
    if row.ephemeral {
        parts.push("ephemeral".to_owned());
    }
    parts.join(", ")
}

pub(super) fn attention_parts(row: &SessionGlance) -> Vec<String> {
    let mut needs = Vec::new();
    if row.waiting > 0 {
        let agents = plural32(row.waiting, "agent", "agents");
        needs.push(format!("{agents} waiting"));
    }
    if row.failed > 0 {
        needs.push(format!("{} failed", row.failed));
    }
    if row.lost > 0 {
        needs.push(format!("{} lost", row.lost));
    }
    needs
}

pub(super) fn execution_parts(row: &SessionGlance) -> Vec<String> {
    let mut parts = Vec::new();
    if row.running > 0 {
        parts.push(format!("{} running", row.running));
    }
    if row.not_started > 0 {
        parts.push(format!("{} not started", row.not_started));
    }
    if parts.is_empty() && row.done > 0 && row.needs_you() == 0 {
        parts.push(format!("{} done", row.done));
    }
    if row.is_empty() {
        parts.push("empty".to_owned());
    }
    parts
}

/// A [`SessionJson`] row as a glance: what its execution counts tell
/// (`--all` reads other machines' JSON, which carries no agent records).
pub(super) fn glance_of_row(row: &SessionJson) -> SessionGlance {
    let exec = &row.exec;
    SessionGlance {
        name: row.name.clone(),
        failed: exec.failed,
        lost: exec.lost,
        running: exec.starting + exec.running + exec.stopping,
        not_started: exec.dormant,
        done: exec.completed + exec.abandoned,
        ephemeral: row.lifetime == Some(SessionLifetime::Ephemeral),
        attached_clients: row.attached_clients,
        ..SessionGlance::default()
    }
}
