//! The palette's New and Resume rows, and resuming a listed conversation.

use phux_client_runtime::control::Topology;
use phux_config_core::labs::{OPENCODE_TIMELINE, lab};
use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::super::native_id;
use super::{NEW, RESUME, launchable, start, target};
use crate::desk::Desk;
use crate::palette::{Item, Target};

/// The palette's launch rows: always New, and an explicit Resume for each
/// conversation only while the lab is unset (once on, the addressable rows
/// already list them).
pub(crate) fn items(desk: &Desk) -> Vec<Item> {
    let Some(lab) = lab(OPENCODE_TIMELINE) else {
        return Vec::new();
    };
    if desk.lab_choice(lab) == Some(false) {
        return Vec::new();
    }
    let mut items = Vec::new();
    if launchable(desk) {
        let detail = target(desk).map_or_else(
            |_| "choose a session and folder first".to_owned(),
            |target| {
                format!(
                    "{} · {} · {}",
                    desk.machines.label(),
                    target.name,
                    target.cwd
                )
            },
        );
        items.push(Item {
            title: "New OpenCode session".to_owned(),
            detail,
            kind: "opencode",
            target: Target::Feature(NEW.to_owned()),
        });
    }
    if desk.lab_choice(lab).is_none()
        && let Some(topology) = desk.connection.topology.as_ref()
    {
        items.extend(
            topology
                .agent_sessions
                .iter()
                .filter(|agent| native_id(agent).is_some())
                .map(|agent| {
                    let (label, session) = listed(topology, &agent.id);
                    Item {
                        title: format!("Resume OpenCode: {label}"),
                        detail: format!("{} · {session}", desk.machines.label()),
                        kind: "opencode",
                        target: Target::Feature(format!("{RESUME}{}", agent.id)),
                    }
                }),
        );
    }
    items
}

/// Run one of [`items`]' rows.
pub(crate) fn palette_run(desk: &mut Desk, id: &str, _tx: &mut Tx) -> bool {
    if let Some(key) = id.strip_prefix(RESUME) {
        resume(desk, key);
        return true;
    }
    if id != NEW {
        return false;
    }
    start(desk);
    true
}

/// What a row calls the conversation and the session to show it in: a
/// satellite resource's host names its session on the hub.
fn listed(topology: &Topology, id: &ResourceId) -> (String, String) {
    let Some(resource) = topology
        .resources
        .iter()
        .find(|resource| &resource.id == id)
    else {
        return ("OpenCode session".to_owned(), String::new());
    };
    let label = resource
        .title
        .as_deref()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or("OpenCode session")
        .to_owned();
    let session = resource.id.host().map_or_else(
        || {
            topology
                .session(resource.session_id)
                .map_or(String::new(), |session| session.name.clone())
        },
        |host| host.as_str().to_owned(),
    );
    (label, session)
}

/// Open a listed OpenCode conversation directly, enabling an unset lab.
fn resume(desk: &mut Desk, key: &str) {
    desk.refresh_labs();
    let Some(lab) = lab(OPENCODE_TIMELINE) else {
        return;
    };
    if desk.lab_choice(lab) == Some(false) {
        return;
    }
    let Some((id, session)) = desk.connection.topology.as_ref().and_then(|topology| {
        topology
            .agent_sessions
            .iter()
            .filter(|agent| native_id(agent).is_some())
            .find(|agent| agent.id.to_string() == key)
            .map(|agent| {
                let (_, session) = listed(topology, &agent.id);
                (agent.id.clone(), session)
            })
    }) else {
        return;
    };
    if desk.lab_choice(lab).is_none() {
        desk.set_lab(lab, true);
    }
    if desk.phone.is_some() {
        desk.phone_pick_pane(&id, &session);
    } else {
        desk.show(&id, &session);
    }
}
