//! The `phux ls --json` document (`SessionListJson`, `schema_version` 4),
//! built from one `GET_STATE` view and the organization records read
//! beside it.
//!
//! One builder for both surfaces: `phux ls --json` serializes it to stdout
//! and the MCP `phux_ls` tool returns it in-process, so the two cannot
//! drift (ADR-0022 §5).

use phux_client_runtime::activation::{core_exec_state, core_lifetime};
use phux_core::activation::ExecState as CoreExecState;
pub use phux_core::session_list::SessionListJson;
use phux_core::session_list::{
    ExecCounts, HostJson, HostSessionJson, ResourceExitJson, ResourceJson, SessionJson,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{
    OrgFilter, RESOURCE_PARENT_KEY, ResourceLifecycle, Scope, SessionLifetime, decode_pane_parent,
};
use phux_protocol::wire::info::{
    ExitFacet, HostInventory, HostSessionInfo, SessionInfo, SessionSnapshot,
};

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::layout::wire::HandleMap;
use crate::org::{OrgError, OrgInventory};
use crate::resource;
use crate::selector::format_terminal_id;
use crate::state::{Degradation, StateView};

pub mod unseen;

/// The full `phux ls --json` and MCP `phux_ls` listing, including pane
/// parents and unseen marks.
///
/// Use [`window_view`] when only the session columns are needed.
///
/// # Errors
///
/// [`crate::state::get_state_on`]'s errors, or a transport failure while
/// reading layouts or records.
pub async fn listing_view(conn: &mut Connection) -> Result<StateView, AttachError> {
    let mut view = window_view(conn).await?;
    read_pane_parents(conn, view.snapshot_mut()).await?;
    let marks = unseen::read(conn, view.snapshot()).await?;
    Ok(view.with_unseen(marks))
}

/// The organization and TUI window counts for `ls -l`, `ls --all`, and
/// `status`, without two metadata reads per local pane.
///
/// # Errors
///
/// [`glance_view`]'s errors or a transport failure reading layouts.
pub async fn window_view(conn: &mut Connection) -> Result<StateView, AttachError> {
    let mut view = glance_view(conn).await?;
    count_layout_windows(conn, &mut view).await?;
    Ok(view)
}

/// First request id [`read_pane_parents`] reads with, clear of the layout
/// and organization reads.
const PARENT_READ_FIRST_REQUEST_ID: u32 = 0x5000;

/// Set each local Terminal's `parent` to the pane it was started from
/// (`phux.parent/v1`), which the snapshot does not carry: for a Terminal the
/// parent is organizational and closing it closes nothing. A refused or
/// malformed read leaves the pane a root.
async fn read_pane_parents(
    conn: &mut Connection,
    snapshot: &mut SessionSnapshot,
) -> Result<(), AttachError> {
    let panes: Vec<usize> = (snapshot.resources.iter().enumerate())
        .filter(|(_, r)| r.kind.is_terminal() && r.id.is_local() && r.parent.is_none())
        .map(|(index, _)| index)
        .collect();
    if panes.is_empty() {
        return Ok(());
    }
    let reads = (panes.iter())
        .map(|&index| {
            let id = snapshot.resources[index].id.clone();
            (Scope::Resource(id), RESOURCE_PARENT_KEY.to_owned())
        })
        .collect();
    let (answers, _) = conn
        .request_metadata_many(PARENT_READ_FIRST_REQUEST_ID, reads)
        .await?
        .into_parts();
    for (index, answer) in panes.into_iter().zip(answers) {
        if let Ok(Some(value)) = answer {
            snapshot.resources[index].parent = decode_pane_parent(&value).map(ResourceId::local);
        }
    }
    Ok(())
}

/// `--process` answers by canonical selector (see [`read_processes`]).
pub type Processes =
    std::collections::HashMap<String, Option<phux_core::process::TerminalProcessState>>;

/// `--process`: each listed Terminal's process facet, keyed by its
/// canonical selector, `None` where the server could not read it; only
/// `session`'s when one is named. `phux ls --process` and MCP `phux_ls`.
///
/// # Errors
///
/// A transport failure.
pub async fn read_processes(
    conn: &mut Connection,
    snapshot: &SessionSnapshot,
    session: Option<&str>,
) -> Result<Processes, AttachError> {
    let session = session.and_then(|name| snapshot.sessions.iter().find(|s| s.name == name));
    let panes: Vec<ResourceId> = session.map_or_else(
        || {
            resource::terminals(snapshot)
                .map(|pane| pane.id.clone())
                .collect()
        },
        |session| {
            resource::terminals_in(snapshot, session.id)
                .map(|pane| pane.id.clone())
                .collect()
        },
    );
    let mut processes = Processes::new();
    // ponytail: one GET_TERMINAL_STATE round trip per pane (it also builds
    // the screen); a batched process read would need a wire command.
    for pane in panes {
        let process = resource::show::terminal_process(conn, &pane, &mut Vec::new()).await?;
        processes.insert(format_terminal_id(&pane), process);
    }
    Ok(processes)
}

/// Set each `list` resource's `process` from `processes`; a resource it
/// has no answer for keeps none.
pub fn with_processes(list: &mut SessionListJson, mut processes: Processes) {
    for row in &mut list.resources {
        row.process = processes.remove(&row.id);
    }
}

/// [`window_view`] without the window counts, which the glance never
/// prints and which cost a read per session: one `GET_STATE` and the
/// organization records, whatever the fleet's size.
pub async fn glance_view(conn: &mut Connection) -> Result<StateView, AttachError> {
    let mut view = crate::state::get_state_on(conn).await?;
    match crate::org::fetch(conn, OrgFilter::All, LAYOUT_READ_FIRST_REQUEST_ID - 0x100).await {
        Ok(inventory) => view = view.with_organization(Some(inventory)),
        Err(OrgError::Attach(err)) => return Err(err),
        Err(OrgError::OutcomeUnknown { .. }) => return Err(AttachError::Disconnected),
        // A refused read (no INVENTORY grant) keeps the snapshot-only
        // listing.
        Err(_) => {}
    }
    count_session_windows(view.snapshot_mut());
    Ok(view)
}

/// Replace each local session's server-reported window count with one read
/// from the session's own resources, when the server reports each
/// resource's session (ADR-0161 §7).
///
/// Such a server's windows are synthesized, one per non-empty session, so
/// the count is whether the session holds a Terminal; [`count_layout_windows`]
/// then replaces it with the arrangement's group count where it can read
/// one.
/// An older server's count is its own and stays.
fn count_session_windows(snapshot: &mut SessionSnapshot) {
    if !resource::reports_sessions(snapshot) {
        return;
    }
    // Small lists usually find a pane immediately. For larger fleets index
    // occupied sessions once instead of rescanning every pane per session.
    if snapshot.sessions.len() <= 8 {
        for i in 0..snapshot.sessions.len() {
            let id = snapshot.sessions[i].id;
            let occupied = resource::terminals_in(snapshot, id).next().is_some();
            snapshot.sessions[i].window_count = u16::from(occupied);
        }
        return;
    }
    let mut occupied: Vec<_> = resource::terminals(snapshot)
        .filter_map(|pane| resource::session_of_info(snapshot, pane))
        .collect();
    occupied.sort_unstable();
    for session in &mut snapshot.sessions {
        session.window_count = u16::from(occupied.binary_search(&session.id).is_ok());
    }
}

/// First request id [`count_layout_windows`] reads layouts with; clear of
/// the `GET_STATE` that fetched the snapshot.
const LAYOUT_READ_FIRST_REQUEST_ID: u32 = 0x4c00;

/// Count each local session's windows the way a TUI or Cockpit shows them.
///
/// Windows are consumer vocabulary (ADR-0017): the tabs are the groups of
/// the session's arrangement, while the server's own `window_count` stays at
/// one per non-empty session however many groups exist. Each session with an
/// arrangement takes its group count; a session never laid out (created
/// headless and not yet attached), or whose arrangement this connection may
/// not read, keeps the server's count. Use a dedicated, unsubscribed
/// connection.
///
/// With organization records in `view`, each arrangement is read by its key
/// from those records; a session without one costs no read.
///
/// # Errors
///
/// Transport failures only; every other layout read failure keeps the
/// server's count.
pub async fn count_layout_windows(
    conn: &mut Connection,
    view: &mut StateView,
) -> Result<(), AttachError> {
    let Some(organization) = view.organization() else {
        return Ok(());
    };
    let mut counts = Vec::new();
    let mut request_id = LAYOUT_READ_FIRST_REQUEST_ID;
    for (index, session) in view.snapshot().sessions.iter().enumerate() {
        let Some(record) = organization.session_by_live(session.id) else {
            continue;
        };
        let Some(key) = record.arrangement else {
            continue;
        };
        let read = crate::org::arrangement(conn, request_id, key).await;
        request_id = request_id.wrapping_add(1);
        match read {
            Ok(value) => {
                let handles = HandleMap::from_pairs(
                    organization
                        .members(&record.key)
                        .map(|member| (member.key, member.live.clone())),
                );
                let (document, _) = crate::layout::wire::from_protocol(&value.document, &handles);
                counts.push((index, document.groups.len()));
            }
            Err(OrgError::Attach(err)) => return Err(err),
            Err(_) => {}
        }
    }
    let sessions = &mut view.snapshot_mut().sessions;
    for (index, groups) in counts {
        sessions[index].window_count = u16::try_from(groups).unwrap_or(u16::MAX);
    }
    Ok(())
}

/// The `phux ls --json` document for one [`listing_view`]: [`document`] with
/// the panes' unseen marks, which no snapshot carries.
#[must_use]
pub fn view_document(view: &StateView) -> SessionListJson {
    let mut list = document(view.snapshot(), view.organization(), view.degradation());
    unseen::annotate(&mut list, view.unseen());
    list
}

/// The stable `phux ls --json` document for one fetched view.
///
/// Sessions are name-sorted, so the document is stable across runs.
/// `degradation` becomes the `unreachable` list: always present, empty when
/// the listing is complete.
///
/// `organization` supplies each session's lifetime, member count, and
/// execution counts (else derived from the snapshot), and every record's
/// full `key`, which a `session:` or `resource:` scope names.
#[must_use]
pub fn document(
    snapshot: &SessionSnapshot,
    organization: Option<&OrgInventory>,
    degradation: &Degradation,
) -> SessionListJson {
    let mut sessions: Vec<_> = snapshot.sessions.iter().collect();
    sessions.sort_by(|a, b| a.name.cmp(&b.name));
    let hosts = host_groups(snapshot, &sessions);
    let entries = sessions
        .into_iter()
        .map(|s| session_json(snapshot, organization, s))
        .collect();
    // `terminals` stays the Terminal-kind inventory (the ids a Terminal-facet
    // verb accepts); every resource is the additive `resources` array.
    let mut keys = std::collections::HashMap::new();
    for record in organization.into_iter().flat_map(|org| &org.resources) {
        if let Some(id) = &record.live {
            // Keep the first match, as OrgInventory::resource_by_live does.
            keys.entry(id).or_insert(record.key);
        }
    }
    let mut terminals = Vec::new();
    let mut resources = Vec::with_capacity(snapshot.resources.len());
    for pane in &snapshot.resources {
        let id = format_terminal_id(&pane.id);
        if resource::is_terminal(pane) {
            terminals.push(id.clone());
        }
        resources.push(ResourceJson {
            id,
            kind: resource::kind_name(pane.kind).to_owned(),
            name: pane.title.clone(),
            parent: pane.parent.as_ref().map(format_terminal_id),
            lifecycle: resource::lifecycle_name(pane.lifecycle).to_owned(),
            exit: pane.exit.as_ref().map(resource_exit_json),
            producer: resource::producer_name(pane).map(str::to_owned),
            control: pane.control.map(|class| class.name().to_owned()),
            key: keys.get(&pane.id).map(ToString::to_string),
            unseen: None,
            process: None,
        });
    }
    SessionListJson::new(entries)
        .with_terminals(terminals)
        .with_resources(resources)
        .with_hosts(hosts)
        .with_hosts_complete(true)
        .with_unreachable(degradation.notices().to_vec())
}

/// One session's [`SessionJson`] row. `keep_empty` and `empty` (ADR-0105)
/// stay for older consumers: `keep_empty` is `lifetime == persistent` and
/// `empty` is `members == 0` (`windows == 0` from a server without lifetime).
///
/// With the session's organization record, `lifetime`, `members`, and
/// `exec` come from it; otherwise from the snapshot: its reported lifetime,
/// the resources it lists in the session, and their lifecycles (a retained
/// exited process counts as completed). `project` is the identity its
/// attributes carry (ADR-0168): the record's, else the snapshot's. `key` is
/// the record's full key text, `None` without a record.
#[must_use]
pub fn session_json(
    snapshot: &SessionSnapshot,
    organization: Option<&OrgInventory>,
    s: &SessionInfo,
) -> SessionJson {
    let record = organization.and_then(|org| {
        s.key
            .and_then(|key| org.session(&key))
            .or_else(|| org.session_by_live(s.id))
    });
    let mut exec = ExecCounts::default();
    let (lifetime, members) = if let (Some(record), Some(org)) = (record, organization) {
        for member in org.members(&record.key) {
            match member.activation.map(|a| core_exec_state(a.state)) {
                // A newer server's state is not counted under any of ours.
                Some(None) => {}
                state => exec.add(state.flatten()),
            }
        }
        (Some(record.lifetime), record.members)
    } else {
        let mut members = 0_u32;
        for info in resource::in_session(snapshot, s.id) {
            members = members.saturating_add(1);
            exec.add(Some(match info.lifecycle {
                ResourceLifecycle::Exited => CoreExecState::Completed,
                _ => CoreExecState::Running,
            }));
        }
        (s.lifetime, members)
    };
    let keep_empty = lifetime.map_or(s.keep_empty, |l| l == SessionLifetime::Persistent);
    let empty = if lifetime.is_some() {
        members == 0
    } else {
        s.is_empty()
    };
    SessionJson {
        name: s.name.clone(),
        windows: s.window_count,
        attached: s.attached_client_count > 0,
        attached_clients: s.attached_client_count,
        keep_empty,
        empty,
        lifetime: lifetime.and_then(core_lifetime),
        members,
        exec,
        project: record
            .and_then(|record| {
                phux_core::project_identity::SessionProject::from_attrs(
                    record
                        .attrs
                        .iter()
                        .map(|(name, value)| (name.as_str(), value.as_str())),
                )
            })
            .or_else(|| crate::project_identity::of_session(s)),
        project_link: record
            .map_or_else(
                || crate::project_identity::link_of_session(s),
                |record| crate::project_identity::link_of_attrs(&record.attrs),
            )
            .map(str::to_owned),
        key: record.map(|record| record.key.to_string()),
        touched: s.touched,
        panes: None,
    }
}

/// A retained resource's exit facet as `ls --json` spells it (ADR-0124).
fn resource_exit_json(exit: &ExitFacet) -> ResourceExitJson {
    ResourceExitJson {
        status: exit.exit_status,
        signal: exit.signal,
        reason: resource::close_reason_name(exit.reason).map(str::to_owned),
        exited_at_ms: exit.exited_at_ms,
        retained_until_ms: exit.retained_until_ms,
    }
}

/// The `hosts` grouping: this host first, then every satellite the hub
/// reported, reachable or not. Always emitted, so a consumer reads the
/// grouping positively instead of inferring it from a missing key.
fn host_groups(snapshot: &SessionSnapshot, sessions: &[&SessionInfo]) -> Vec<HostJson> {
    // Preserve the first Terminal in snapshot order as the fallback when
    // neither recent input nor the legacy window names a live Terminal.
    let mut panes = std::collections::HashMap::new();
    for pane in resource::terminals(snapshot) {
        if let Some(id) = resource::session_of_info(snapshot, pane) {
            let (count, _) = panes.entry(id).or_insert((0_u16, &pane.id));
            *count = count.saturating_add(1);
        }
    }
    let mut groups = vec![HostJson {
        host: None,
        local: true,
        reachable: true,
        unreachable: None,
        sessions: sessions
            .iter()
            .map(|s| local_host_session(snapshot, s, panes.get(&s.id).copied()))
            .collect(),
    }];
    groups.extend(snapshot.hosts().iter().map(satellite_host_group));
    groups
}

fn local_host_session(
    snapshot: &SessionSnapshot,
    s: &SessionInfo,
    panes: Option<(u16, &ResourceId)>,
) -> HostSessionJson {
    HostSessionJson {
        name: s.name.clone(),
        id: s.id.get(),
        windows: s.window_count,
        panes: panes.map_or(0, |(count, _)| count),
        attached: s.attached_client_count > 0,
        attached_clients: s.attached_client_count,
        active_terminal: panes.map(|(_, first)| {
            let recent = resource::recent_terminal(snapshot, s);
            format_terminal_id(recent.as_ref().unwrap_or(first))
        }),
    }
}

fn satellite_host_group(host: &HostInventory) -> HostJson {
    let mut sessions: Vec<_> = host.sessions.iter().collect();
    sessions.sort_by(|a, b| a.name.cmp(&b.name));
    HostJson {
        host: Some(host.host.to_string()),
        local: false,
        reachable: host.is_reachable(),
        unreachable: host.unreachable.clone(),
        sessions: sessions.into_iter().map(satellite_host_session).collect(),
    }
}

fn satellite_host_session(s: &HostSessionInfo) -> HostSessionJson {
    HostSessionJson {
        name: s.name.clone(),
        id: s.id.get(),
        windows: s.window_count,
        panes: s.pane_count,
        attached: s.attached_client_count > 0,
        attached_clients: s.attached_client_count,
        active_terminal: s.active_resource.as_ref().map(format_terminal_id),
    }
}

#[cfg(test)]
mod tests;
