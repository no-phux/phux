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
use phux_client_runtime::control::Status as ConnectionStatus;
use phux_config_core::labs::{OPENCODE_TIMELINE, lab};
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::ids::{ResourceId, SessionKey};
use phux_protocol::native_agent::{NativeIntegrationCatalog, SpawnedNativeAgent};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use rune::{El, Tx, col, text};
use rune_kit::ButtonVariant;

use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Button, Size};

mod palette;
mod status;

pub(crate) use palette::{items, palette_run};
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

/// What this window keeps of an in-app launch.
#[derive(Debug, Default)]
pub(super) struct Launch {
    pending: Option<Pending>,
    pub(super) status: Option<Status>,
    /// One budget for every step of this launch; later steps never extend it.
    deadline: Option<Instant>,
}

/// The exact request one step was sent as: a stale answer for any other
/// client, epoch, incarnation, machine or request is not this window's.
#[derive(Debug, Clone)]
struct Fence {
    client: Weak<Client>,
    request_id: u32,
    epoch: u64,
    server: Option<Vec<u8>>,
    machine: (u64, Option<String>),
    /// The person's choice when they asked: auto-open only if they stayed.
    choice: u64,
}

#[derive(Debug)]
enum Pending {
    /// The host's catalog was asked for; nothing has started yet.
    Catalog { fence: Fence, target: LaunchTarget },
    /// A launch was sent; the server has not answered yet.
    Receipt { fence: Fence, target: LaunchTarget },
    /// The exact resources were named; wait for the agent to publish.
    Waiting {
        fence: Fence,
        target: LaunchTarget,
        launched: SpawnedNativeAgent,
        next: Instant,
    },
}

/// The exact place a launch was asked for, held across the wait.
#[derive(Debug, Clone)]
struct LaunchTarget {
    session_id: u32,
    session: SessionKey,
    name: String,
    cwd: String,
}

impl Fence {
    fn new(desk: &Desk, client: &Arc<Client>, request_id: u32, choice: u64) -> Self {
        Self {
            client: Arc::downgrade(client),
            request_id,
            epoch: desk.connection_epoch(),
            server: desk.live_server_identity(),
            machine: (desk.machine_generation(), desk.machines.current.clone()),
            choice,
        }
    }

    /// Whether this window is still the same window on the same qualified
    /// connection that sent the request.
    fn holds(&self, desk: &Desk) -> bool {
        let Some(client) = desk.connection.client.as_ref() else {
            return false;
        };
        desk.connection_owns_client(client)
            && Weak::ptr_eq(&self.client, &Arc::downgrade(client))
            && desk.connection_epoch() == self.epoch
            && desk.live_server_identity().as_deref() == self.server.as_deref()
            && self.machine == (desk.machine_generation(), desk.machines.current.clone())
            && desk.opencode_source_qualified()
            && client.status() == ConnectionStatus::Attached
    }
}

impl Pending {
    const fn request_id(&self) -> u32 {
        match self {
            Self::Catalog { fence, .. }
            | Self::Receipt { fence, .. }
            | Self::Waiting { fence, .. } => fence.request_id,
        }
    }

    fn holds(&self, desk: &Desk) -> bool {
        match self {
            Self::Catalog { fence, .. }
            | Self::Receipt { fence, .. }
            | Self::Waiting { fence, .. } => fence.holds(desk),
        }
    }

    /// What a pending step means once it can no longer be answered: a
    /// catalog read promised nothing, while a sent launch may have started.
    const fn lost(&self) -> Status {
        match self {
            Self::Catalog { .. } => Status::Cancelled,
            Self::Receipt { .. } | Self::Waiting { .. } => Status::Unknown,
        }
    }

    /// A step that outlived the launch's one budget: a catalog read started
    /// nothing, while a sent launch may have started and is never replayed.
    const fn timeout(&self) -> Status {
        match self {
            Self::Catalog { .. } => Status::NoAnswer,
            Self::Receipt { .. } | Self::Waiting { .. } => Status::Unknown,
        }
    }
}

/// Whether this connection advertises the host-local launch capability, so
/// an older server shows no dead control.
fn launchable(desk: &Desk) -> bool {
    !desk.connection_terminal()
        && desk.connection.client.as_ref().is_some_and(|client| {
            client.server().is_some_and(|server| {
                server
                    .features_ext
                    .contains(ServerFeatureExt::NativeAgentLaunch)
            })
        })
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

const fn set(desk: &mut Desk, status: Option<Status>) {
    desk.features.opencode.launch.status = status;
}

/// End the current launch with `status` and release its budget, so no later
/// poll or late reply can reopen it.
const fn finish(desk: &mut Desk, status: Option<Status>) {
    let launch = &mut desk.features.opencode.launch;
    launch.status = status;
    launch.deadline = None;
}

/// Whether the person has explicitly turned the OpenCode timeline off.
fn opted_out(desk: &Desk) -> bool {
    lab(OPENCODE_TIMELINE).is_some_and(|lab| desk.lab_choice(lab) == Some(false))
}

/// Ask the executing host to start OpenCode in the session on screen.
pub(super) fn start(desk: &mut Desk) {
    if lab(OPENCODE_TIMELINE).is_none()
        || opted_out(desk)
        || desk.features.opencode.launch.pending.is_some()
    {
        return;
    }
    let target = match target(desk) {
        Ok(target) => target,
        Err(status) => {
            set(desk, Some(status));
            return;
        }
    };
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
        .is_some_and(|pending| pending.request_id() == request_id);
    if !ours {
        return false;
    }
    let Some(pending) = desk.features.opencode.launch.pending.take() else {
        return false;
    };
    if !desk.connection_owns_client(client) {
        finish(desk, Some(pending.lost()));
        return true;
    }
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
    // in flight; nothing has started, so nothing may start now.
    if opted_out(desk) {
        finish(desk, Some(Status::Disabled));
        return true;
    }
    if matches!(result, CommandResult::Error { .. }) {
        finish(desk, Some(Status::Refused));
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
        finish(desk, Some(pending.lost()));
        return true;
    }
    if deadline.is_none_or(|deadline| now >= deadline) {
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
    let held = desk
        .features
        .opencode
        .launch
        .pending
        .as_ref()
        .is_some_and(|pending| pending.holds(desk));
    if held {
        return false;
    }
    let launch = &mut desk.features.opencode.launch;
    let Some(pending) = launch.pending.take() else {
        return false;
    };
    launch.status = Some(pending.lost());
    launch.deadline = None;
    true
}

/// The New action on Sessions and the sidebar, with its factual status.
pub(crate) fn action(desk: &Desk, t: &Tokens) -> Option<El> {
    let lab = lab(OPENCODE_TIMELINE)?;
    if desk.lab_choice(lab) == Some(false) || !launchable(desk) {
        return desk
            .features
            .opencode
            .launch
            .status
            .map(|_| status_el(desk, t));
    }
    let size = Size::SMALL.touch(desk.phone.is_some());
    let label = if desk.phone.is_some() && t.large_text() {
        "New OpenCode"
    } else {
        "New OpenCode session"
    };
    let pending = desk.features.opencode.launch.pending.is_some();
    let new = Button::new("opencode-new-session", label, ButtonVariant::Outline, size)
        .disabled(pending)
        .build(t);
    // A held button keeps the single-flight guard visible and never runs.
    let new = if pending {
        new
    } else {
        new.on_press(|desk: &mut Desk| start(desk))
    };
    Some(
        col()
            .w_full()
            .gap(t.space.s2)
            .child(new)
            .child(status_el(desk, t)),
    )
}

/// The action's status line, always present: the resolved target while idle,
/// else what the launch is actually doing.
fn status_el(desk: &Desk, t: &Tokens) -> El {
    let words = desk.features.opencode.launch.status.map_or_else(
        || {
            target(desk).map_or_else(
                |status| status.words().to_owned(),
                |target| {
                    format!(
                        "{} · {} · {}",
                        desk.machines.label(),
                        target.name,
                        target.cwd
                    )
                },
            )
        },
        |status| status.words().to_owned(),
    );
    text(words)
        .key("opencode-launch-status")
        .role("status")
        .w_full()
        .font(t.phone.body)
        .color(t.roles.text.dim.paint())
        .wrap_anywhere()
}
