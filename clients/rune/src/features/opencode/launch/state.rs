//! The launch state: what one in-app launch holds, and the exact request,
//! client, epoch, incarnation, machine and view choice that fence it.

use std::sync::{Arc, Weak};
use std::time::Instant;

use phux_client_runtime::Client;
use phux_client_runtime::control::Status as ConnectionStatus;
use phux_protocol::ids::SessionKey;
use phux_protocol::native_agent::SpawnedNativeAgent;

use super::Status;
use crate::desk::Desk;

/// What this window keeps of an in-app launch.
#[derive(Debug, Default)]
pub(crate) struct Launch {
    pub(super) pending: Option<Pending>,
    pub(crate) status: Option<Status>,
    /// One budget for every step of this launch; later steps never extend it.
    pub(super) deadline: Option<Instant>,
    /// The view choice whose missing target left a preflight status, so
    /// moving to a valid target clears it.
    pub(super) preflight: Option<(u64, u64)>,
}

/// The exact request one step was sent as: a stale answer for any other
/// client, epoch, incarnation, machine or request is not this window's.
#[derive(Debug, Clone)]
pub(super) struct Fence {
    pub(super) client: Weak<Client>,
    pub(super) request_id: u32,
    /// The runtime epoch when the request was sent: the authority a fast
    /// reconnect advances before the window observes its topology.
    pub(super) live_epoch: u64,
    /// The window's qualified topology epoch when the request was sent.
    pub(super) epoch: u64,
    pub(super) server: Option<Vec<u8>>,
    pub(super) machine: (u64, Option<String>),
    /// The person's choice when they asked: auto-open only if they stayed.
    pub(super) choice: (u64, u64),
    /// Recovery can replace the pane without an explicit navigation action.
    pub(super) origin: Option<phux_protocol::ids::ResourceId>,
}

#[derive(Debug)]
pub(super) enum Pending {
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
pub(super) struct LaunchTarget {
    pub(super) session_id: u32,
    pub(super) session: SessionKey,
    pub(super) name: String,
    pub(super) cwd: String,
}

impl Fence {
    pub(super) fn new(desk: &Desk, client: &Arc<Client>, request_id: u32) -> Self {
        Self {
            client: Arc::downgrade(client),
            request_id,
            live_epoch: client.with_control(|control| control.connection_epoch()),
            epoch: desk.connection_epoch(),
            server: desk.live_server_identity(),
            machine: (desk.machine_generation(), desk.machines.current.clone()),
            choice: desk.view_choice(),
            origin: desk.shown_resource().cloned(),
        }
    }

    /// Whether this window is still the same window on the same qualified
    /// connection that sent the request.
    pub(super) fn holds(&self, desk: &Desk) -> bool {
        let Some(client) = desk.connection.client.as_ref() else {
            return false;
        };
        desk.connection_owns_client(client)
            && Weak::ptr_eq(&self.client, &Arc::downgrade(client))
            && client.with_control(|control| control.connection_epoch()) == self.live_epoch
            && desk.connection_epoch() == self.epoch
            && desk.live_server_identity().as_deref() == self.server.as_deref()
            && self.machine == (desk.machine_generation(), desk.machines.current.clone())
            && desk.opencode_source_qualified()
            && client.status() == ConnectionStatus::Attached
    }
}

impl Pending {
    pub(super) const fn fence(&self) -> &Fence {
        match self {
            Self::Catalog { fence, .. }
            | Self::Receipt { fence, .. }
            | Self::Waiting { fence, .. } => fence,
        }
    }

    /// Whether `client` sent this request. A same-`request_id` reply for any
    /// other client is foreign and must not touch this window's launch.
    pub(super) fn owns(&self, client: &Client) -> bool {
        std::ptr::eq(self.fence().client.as_ptr(), client)
    }

    pub(super) const fn request_id(&self) -> u32 {
        match self {
            Self::Catalog { fence, .. }
            | Self::Receipt { fence, .. }
            | Self::Waiting { fence, .. } => fence.request_id,
        }
    }

    pub(super) fn holds(&self, desk: &Desk) -> bool {
        match self {
            Self::Catalog { fence, .. }
            | Self::Receipt { fence, .. }
            | Self::Waiting { fence, .. } => fence.holds(desk),
        }
    }

    /// What a pending step means once it can no longer be answered: a
    /// catalog read promised nothing, while a sent launch may have started.
    pub(super) const fn lost(&self) -> Status {
        match self {
            Self::Catalog { .. } => Status::Cancelled,
            Self::Receipt { .. } | Self::Waiting { .. } => Status::Unknown,
        }
    }

    /// A step that outlived the launch's one budget: a catalog read started
    /// nothing, while a sent launch may have started and is never replayed.
    pub(super) const fn timeout(&self) -> Status {
        match self {
            Self::Catalog { .. } => Status::NoAnswer,
            Self::Receipt { .. } | Self::Waiting { .. } => Status::Unknown,
        }
    }
}
