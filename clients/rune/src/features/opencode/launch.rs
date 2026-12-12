//! Starting and resuming OpenCode from the window itself: the New action in
//! Sessions and the sidebar, and the palette rows that reach a known
//! conversation without typing into a terminal.
//!
//! A launch is three correlated steps on the one attached client: read the
//! executing host's integration catalog, ask it for the configured
//! `opencode` profile in the selected session's durable key and absolute
//! topology cwd, then wait for that exact agent, parent and native id to
//! appear in the topology. The reply names resources; it is not readiness.
//! Every step is fenced by the client, epoch, server incarnation, machine
//! and request id it was sent under, and a lost reply is Unknown, never
//! replayed.

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use phux_client_runtime::Client;
use phux_client_runtime::control::ControlPlane;
use phux_config_core::labs::{OPENCODE_TIMELINE, lab};
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::ids::{ResourceId, SessionKey};
use phux_protocol::native_agent::{NativeIntegrationCatalog, SpawnedNativeAgent};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use rune::Tx;

use crate::desk::Desk;

mod action;
mod palette;
mod state;
mod status;

pub(crate) use action::action;
pub(crate) use palette::{items, palette_run};
pub(super) use state::Launch;
use state::{Fence, LaunchTarget, Pending};
pub(super) use status::Status;

/// The configured integration this window launches. Clients never supply a
/// command line; the host resolves the installed profile itself.
const INTEGRATION: &str = "opencode";
/// The stable palette ids: start one, or resume the exact listed resource.
const NEW: &str = "opencode:new";
const RESUME: &str = "opencode:resume:";
/// How often a starting launch re-reads the graph. Native-id publication
/// emits no spawn event, so this bounded read is how it is found.
const POLL: Duration = Duration::from_millis(250);
/// How long a launch may stay unconfirmed before the window stops polling.
const DEADLINE: Duration = Duration::from_secs(15);

/// Whether this connection advertises the host-local launch capability, so
/// an older server shows no dead control.
pub(super) fn launchable(desk: &Desk) -> bool {
    !desk.connection_terminal()
        && desk.connection.client.as_ref().is_some_and(|client| {
            client.server().is_some_and(|server| {
                server
                    .features_ext
                    .contains(ServerFeatureExt::NativeAgentLaunch)
            })
        })
}

/// The executing host's directory for display: up to two path components
/// stay whole, and a deeper path keeps its leaf behind `/…/`. Whole
/// components only; never the local UI device's `$HOME` alias, which would
/// lie about a remote host.
pub(super) fn compact_cwd(cwd: &str) -> String {
    let components = cwd.split('/').filter(|part| !part.is_empty()).count();
    if components <= 2 {
        return cwd.to_owned();
    }
    cwd.rsplit('/')
        .find(|part| !part.is_empty())
        .map_or_else(|| cwd.to_owned(), |leaf| format!("/…/{leaf}"))
}

/// The session and directory a launch would use, or why it cannot start.
fn target(desk: &Desk) -> Result<LaunchTarget, Status> {
    let (session_id, session, name) = desk.selected_local_session().ok_or(Status::NoSession)?;
    let cwd = desk.executing_host_cwd(session_id).ok_or(Status::NoCwd)?;
    Ok(LaunchTarget {
        session_id,
        session,
        name,
        cwd,
    })
}

/// Drop the runtime's local correlation for this request after the window
/// stops waiting, so a later explicit action can ask again. Nothing is sent
/// or cancelled; a launch that already reached the host is never replayed.
fn forget(desk: &Desk, fence: &Fence) {
    let Some(client) = desk.connection.client.as_ref() else {
        return;
    };
    if desk.connection_owns_client(client) && Weak::ptr_eq(&fence.client, &Arc::downgrade(client)) {
        let _ = client.forget_native_request(fence.request_id);
    }
}

const fn set(desk: &mut Desk, status: Option<Status>) {
    let launch = &mut desk.features.opencode.launch;
    launch.status = status;
    launch.preflight = None;
}

/// End the current launch with `status` and release its budget, so no later
/// poll or late reply can reopen it.
const fn finish(desk: &mut Desk, status: Option<Status>) {
    let launch = &mut desk.features.opencode.launch;
    launch.status = status;
    launch.deadline = None;
    launch.preflight = None;
}

/// Whether the person has explicitly turned the OpenCode timeline off.
fn opted_out(desk: &Desk) -> bool {
    lab(OPENCODE_TIMELINE).is_some_and(|lab| desk.lab_choice(lab) == Some(false))
}

/// Ask the executing host to start OpenCode in the session on screen.
pub(super) fn start(desk: &mut Desk) {
    desk.refresh_labs();
    if lab(OPENCODE_TIMELINE).is_none()
        || opted_out(desk)
        || desk.features.opencode.launch.pending.is_some()
    {
        return;
    }
    let target = match target(desk) {
        Ok(target) => target,
        Err(status) => {
            let choice = desk.view_choice();
            let launch = &mut desk.features.opencode.launch;
            launch.status = Some(status);
            launch.preflight = Some(choice);
            return;
        }
    };
    desk.features.opencode.launch.preflight = None;
    let Some(client) = desk.connection.client.clone() else {
        set(desk, Some(Status::Unavailable));
        return;
    };
    if !desk.opencode_source_qualified() {
        set(desk, Some(Status::Unavailable));
        return;
    }
    let Some(request_id) = client.list_native_integrations() else {
        set(desk, Some(Status::Unavailable));
        return;
    };
    let fence = Fence::new(desk, &client, request_id, desk.view_choice());
    let launch = &mut desk.features.opencode.launch;
    launch.pending = Some(Pending::Catalog { fence, target });
    launch.status = Some(Status::Checking);
    launch.deadline = Some(Instant::now() + DEADLINE);
}

/// A correlated reply the launch asked for; true when it was this feature's.
pub(crate) fn command_result(
    desk: &mut Desk,
    client: &Client,
    request_id: u32,
    result: &CommandResult,
) -> bool {
    let ours = desk
        .features
        .opencode
        .launch
        .pending
        .as_ref()
        .is_some_and(|pending| {
            pending.request_id() == request_id
                && pending.owns(client)
                && desk.connection_owns_client(client)
        });
    if !ours {
        return false;
    }
    let Some(pending) = desk.features.opencode.launch.pending.take() else {
        return false;
    };
    match pending {
        Pending::Catalog { fence, target } => catalogued(desk, fence, target, result),
        Pending::Receipt { fence, target } => receipt(desk, fence, target, result),
        Pending::Waiting {
            fence,
            target,
            launched,
            next,
        } => {
            desk.features.opencode.launch.pending = Some(Pending::Waiting {
                fence,
                target,
                launched,
                next,
            });
            true
        }
    }
}

fn catalogued(desk: &mut Desk, fence: Fence, target: LaunchTarget, result: &CommandResult) -> bool {
    if !fence.holds(desk) {
        finish(desk, Some(Status::Cancelled));
        return true;
    }
    // The person may have turned the timeline off while the catalog read was
    // in flight, including from config.toml; nothing has started, so nothing
    // may start now.
    desk.refresh_labs();
    if opted_out(desk) {
        finish(desk, Some(Status::Disabled));
        return true;
    }
    if let CommandResult::Error { code, .. } = result {
        let unknown = code == &ErrorCode::UNREADABLE_REPLY
            || matches!(
                code,
                ErrorCode::InputDeliveryUnknown
                    | ErrorCode::IncarnationChanged
                    | ErrorCode::InternalError
                    | ErrorCode::Unknown(_)
            );
        finish(
            desk,
            Some(if unknown {
                Status::Cancelled
            } else {
                Status::Refused
            }),
        );
        return true;
    }
    if !available(result) {
        finish(desk, Some(Status::Unavailable));
        return true;
    }
    let Some(client) = desk.connection.client.clone() else {
        finish(desk, Some(Status::Cancelled));
        return true;
    };
    let Some(request_id) =
        client.launch_native_integration(INTEGRATION, target.session, &target.cwd)
    else {
        finish(desk, Some(Status::Refused));
        return true;
    };
    let fence = Fence {
        request_id,
        ..fence
    };
    desk.features.opencode.launch.pending = Some(Pending::Receipt { fence, target });
    set(desk, Some(Status::Starting));
    true
}

/// Whether the catalog names the configured integration as runnable here.
fn available(result: &CommandResult) -> bool {
    let CommandResult::OkWith(CommandValue::Json(json)) = result else {
        return false;
    };
    let Ok(catalog) = serde_json::from_str::<NativeIntegrationCatalog>(json) else {
        return false;
    };
    catalog
        .integrations
        .iter()
        .any(|integration| integration.integration == INTEGRATION && integration.native_available)
}

fn receipt(desk: &mut Desk, fence: Fence, target: LaunchTarget, result: &CommandResult) -> bool {
    if !fence.holds(desk) {
        finish(desk, Some(Status::Unknown));
        return true;
    }
    match result {
        CommandResult::OkWith(CommandValue::Json(json)) => {
            if let Ok(launched) = serde_json::from_str::<SpawnedNativeAgent>(json) {
                desk.features.opencode.launch.pending = Some(Pending::Waiting {
                    fence,
                    target,
                    launched,
                    next: Instant::now() + POLL,
                });
            } else {
                finish(desk, Some(Status::Unknown));
            }
        }
        CommandResult::Error { code, .. } => {
            let unknown = code == &ErrorCode::UNREADABLE_REPLY
                || matches!(
                    code,
                    ErrorCode::InputDeliveryUnknown
                        | ErrorCode::IncarnationChanged
                        | ErrorCode::InternalError
                        | ErrorCode::Unknown(_)
                );
            finish(
                desk,
                Some(if unknown {
                    Status::Unknown
                } else {
                    Status::Refused
                }),
            );
        }
        _ => finish(desk, Some(Status::Unknown)),
    }
    true
}

/// The exact launched agent once it is listed by its own id, parent, target
/// session and nonblank native id, with its guardian a local Terminal in
/// that session and the intended durable key still naming it.
pub(super) fn arrived(
    desk: &Desk,
    launched: &SpawnedNativeAgent,
    session_id: u32,
    session_key: SessionKey,
) -> Option<ResourceId> {
    let topology = desk.connection.topology.as_ref()?;
    topology
        .pane(&launched.parent)
        .filter(|pane| pane.session_id == session_id && pane.terminal_id.host().is_none())?;
    topology
        .session(session_id)
        .filter(|session| session.key == Some(session_key))?;
    let agent = topology
        .agent_sessions
        .iter()
        .find(|agent| agent.id == launched.agent)?;
    let listed = topology
        .resources
        .iter()
        .any(|resource| resource.id == launched.agent && resource.session_id == session_id);
    (agent.parent.as_ref() == Some(&launched.parent) && listed && super::native_id(agent).is_some())
        .then(|| launched.agent.clone())
}

/// Pace every step of a launch against its one budget and open the exact
/// session once it publishes. A late reply after a timeout finds no pending
/// and is ignored; nothing is replayed. True when what is drawn changed.
pub(super) fn poll(desk: &mut Desk, now: Instant, tx: &mut Tx) -> bool {
    let Some(pending) = desk.features.opencode.launch.pending.take() else {
        return false;
    };
    let deadline = desk.features.opencode.launch.deadline;
    if !pending.holds(desk) {
        forget(desk, pending.fence());
        finish(desk, Some(pending.lost()));
        return true;
    }
    if deadline.is_none_or(|deadline| now >= deadline) {
        forget(desk, pending.fence());
        finish(desk, Some(pending.timeout()));
        return true;
    }
    let Pending::Waiting {
        fence,
        target,
        launched,
        mut next,
    } = pending
    else {
        desk.features.opencode.launch.pending = Some(pending);
        tx.wake_after(POLL);
        return false;
    };
    if let Some(agent) = arrived(desk, &launched, target.session_id, target.session) {
        return opened(desk, &fence, &target, &agent);
    }
    if now >= next {
        next = now + POLL;
        if desk.opencode_source_qualified()
            && let Some(client) = desk.connection.client.as_ref()
        {
            client.with_control(ControlPlane::refresh_topology);
        }
    }
    desk.features.opencode.launch.pending = Some(Pending::Waiting {
        fence,
        target,
        launched,
        next,
    });
    tx.wake_after(POLL);
    false
}

/// Show the arrived conversation if the person is still where they asked
/// from, enabling an unset lab on this one explicit action.
fn opened(desk: &mut Desk, fence: &Fence, target: &LaunchTarget, agent: &ResourceId) -> bool {
    desk.refresh_labs();
    let Some(lab) = lab(OPENCODE_TIMELINE) else {
        finish(desk, None);
        return true;
    };
    if desk.view_choice() != fence.choice {
        finish(desk, Some(Status::Elsewhere));
        return true;
    }
    if desk.lab_choice(lab) == Some(false) {
        finish(desk, Some(Status::Off));
        return true;
    }
    if desk.lab_choice(lab).is_none() {
        desk.set_lab(lab, true);
    }
    let name = desk
        .connection
        .topology
        .as_ref()
        .and_then(|topology| topology.session(target.session_id))
        .map_or_else(|| target.name.clone(), |session| session.name.clone());
    finish(desk, None);
    if desk.phone.is_some() {
        desk.phone_pick_pane(agent, &name);
    } else {
        desk.show(agent, &name);
    }
    true
}

/// Retire a launch this window can no longer answer for, honestly and
/// synchronously, before anything reads the graph. True when it changed.
pub(super) fn retire(desk: &mut Desk) -> bool {
    let changed = refresh_preflight(desk);
    let held = desk
        .features
        .opencode
        .launch
        .pending
        .as_ref()
        .is_some_and(|pending| pending.holds(desk));
    if held {
        return changed;
    }
    let pending = desk.features.opencode.launch.pending.take();
    let Some(pending) = pending else {
        return changed;
    };
    forget(desk, pending.fence());
    let launch = &mut desk.features.opencode.launch;
    launch.status = Some(pending.lost());
    launch.deadline = None;
    launch.preflight = None;
    true
}

/// Clear a missing-target status once the window reaches a usable target, or
/// the person navigates away from the choice that produced it.
fn refresh_preflight(desk: &mut Desk) -> bool {
    let launch = &desk.features.opencode.launch;
    let Some(status) = launch.status else {
        return false;
    };
    let clear = match status {
        Status::NoSession | Status::NoCwd => launch
            .preflight
            .is_some_and(|choice| desk.view_choice() != choice || target(desk).is_ok()),
        // These named the lab's own toggle; they go when it is turned back on.
        Status::Disabled | Status::Off => !opted_out(desk),
        _ => false,
    };
    if !clear {
        return false;
    }
    let launch = &mut desk.features.opencode.launch;
    launch.status = None;
    launch.preflight = None;
    true
}
