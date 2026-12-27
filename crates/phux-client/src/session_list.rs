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
use phux_protocol::wire::frame::{ResourceLifecycle, SessionLifetime};
use phux_protocol::wire::info::{
    ExitFacet, HostInventory, HostSessionInfo, SessionInfo, SessionSnapshot,
};

use crate::org::OrgInventory;
use crate::resource;
use crate::selector::format_terminal_id;
use crate::state::Degradation;

pub mod unseen;

/// `--process` answers by canonical selector (see [`read_processes`]).
pub type Processes =
    std::collections::HashMap<String, Option<phux_core::process::TerminalProcessState>>;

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
pub(crate) fn session_json(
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
