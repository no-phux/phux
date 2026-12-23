//! Resource geometry requests and non-resizing subscription intent.

use super::subscriptions::Origin;
use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::wire::frame::{AttachSize, TerminalRole};

use super::{
    ControlPlane, EngineEvent, EngineOutcome, FrameKind, ResourceId, Status, ViewportInfo,
};

/// Desired geometry and whether it still awaits the current attach barrier.
#[derive(Debug)]
pub(super) struct ViewportIntent {
    pub(super) desired: ViewportInfo,
    pub(super) pending: bool,
}

/// A size for one terminal's next `ATTACH_RESOURCE`, and the request that
/// carried it once one has.
#[derive(Debug, Clone)]
pub(super) struct AttachSizeHint {
    terminal: ResourceId,
    size: AttachSize,
    request: Option<u32>,
}

impl ControlPlane {
    /// The size `terminal_id` is about to be shown at, so its next
    /// `ATTACH_RESOURCE` (this caller's, or a session switch's) carries it
    /// when the server advertises `features_ext2.ATTACH_SIZE`: the first
    /// screen comes at that size and no `RESIZE_TERMINAL`, nor a second
    /// screen, follows. A connection's first session `ATTACH` admitting it
    /// sends the size just ahead instead
    /// (`size_ahead_of_session_attach`). Replaces an earlier hint;
    /// one terminal at a time.
    pub fn set_attach_size(&mut self, terminal_id: &ResourceId, size: AttachSize) {
        // Already on its way with this size: keep the request that carries it.
        if self.attach_sent_size(terminal_id) == Some(size) {
            return;
        }
        self.attach_size = Some(AttachSizeHint {
            terminal: terminal_id.clone(),
            size,
            request: None,
        });
    }

    /// The hint, as yet unsent on a new connection.
    pub(super) const fn unsend_attach_size(&mut self) {
        if let Some(hint) = &mut self.attach_size {
            hint.request = None;
        }
    }

    /// The size `terminal_id`'s attach still in flight carried, if any: only
    /// while that very request is the one in flight. A caller about to
    /// resize it to that size has nothing to send.
    #[must_use]
    pub fn attach_sent_size(&self, terminal_id: &ResourceId) -> Option<AttachSize> {
        self.attach_size
            .as_ref()
            .filter(|hint| &hint.terminal == terminal_id && hint.request.is_some())
            .filter(|hint| {
                self.attach_request_for_terminal(terminal_id) == hint.request
                    || (self.active_attach_id == hint.request
                        && self.terminal_attach_pending(terminal_id))
            })
            .map(|hint| hint.size)
    }

    /// The first session `ATTACH` of a connection that casts no geometry
    /// vote admits a hinted terminal with no size of its own: its size goes
    /// out as a `RESIZE_TERMINAL` just ahead of the `ATTACH`, so the screen
    /// the attach captures is already at it. Gated on `ATTACH_SIZE`, whose
    /// server sends a reflow's owed resync before a fresh capture: one
    /// screen. True when it went out; the caller records the `ATTACH` as
    /// carrying it once that is queued.
    pub(super) fn size_ahead_of_session_attach(&mut self) -> bool {
        let Some(hint) = self.attach_size.clone() else {
            return false;
        };
        if self.votes_on_geometry()
            || !self.terminal_attach_pending(&hint.terminal)
            || self.pending_attach_size(&hint.terminal).is_none()
        {
            return false;
        }
        self.queue_frame(&FrameKind::ResizeTerminal {
            terminal_id: hint.terminal,
            cols: hint.size.cols,
            rows: hint.size.rows,
            cell_px: hint.size.cell_px,
        });
        true
    }

    /// The hinted size an attach of `terminal_id` being queued now carries:
    /// only a local Terminal on a server that takes it, never one attached
    /// without a geometry vote (a prefetch, a preserving subscription).
    pub(super) fn pending_attach_size(&self, terminal_id: &ResourceId) -> Option<AttachSize> {
        let supported = terminal_id.is_local()
            && !self.preserve_terminal_geometry.contains(terminal_id)
            && self.resource_kind_of(terminal_id) == phux_protocol::ResourceKind::Terminal
            && self
                .server
                .as_ref()
                .is_some_and(|server| server.features_ext2.contains(ServerFeatureExt2::AttachSize));
        self.attach_size
            .as_ref()
            .filter(|hint| supported && hint.request.is_none() && &hint.terminal == terminal_id)
            .map(|hint| hint.size)
    }

    /// The hint went out with attach `request`.
    pub(super) const fn attach_size_sent(&mut self, request: u32) {
        if let Some(hint) = self.attach_size.as_mut() {
            hint.request = Some(request);
        }
    }
}

/// Local disposition of a targeted geometry request, never a server receipt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalResizeOutcome {
    /// Exactly one `RESIZE_TERMINAL` was queued. Read authoritative frames
    /// for the resulting geometry; this does not claim the server applied it.
    Queued,
    /// An axis was zero or exceeded the wire's `u16` range. Nothing was sent.
    InvalidSize,
    /// The terminal's configured attach role is observe-only. Nothing was sent.
    Observer,
    /// No live, confirmed subscription and current ready replica. Nothing was sent.
    NotReady,
}

impl ControlPlane {
    /// Submit desired viewport cells, clamping zero axes to one.
    ///
    /// The session viewport is a subscriber vote: the server applies its size
    /// policy across relevant subscribed terminals of the attached session,
    /// not just its active pane. Ordinary per-terminal subscriptions outside
    /// that session receive separate exact resizes. Preserving subscriptions
    /// and viewers skip that exact fanout; a session viewer still casts its
    /// viewport vote, as specified by L1.
    ///
    /// Desired geometry survives reconnect and changes during ATTACH are sent
    /// after `ATTACH_READY`. An explicit same-size submission reasserts intent;
    /// queuing is not application, and published grids remain authoritative.
    pub fn resize_viewport(&mut self, cols: u16, rows: u16) {
        self.viewport.desired = ViewportInfo::new(cols.max(1), rows.max(1));
        self.viewport.pending = true;
        self.publish_viewport();
    }

    pub(super) fn publish_viewport(&mut self) {
        if !self.viewport.pending
            || !self.handshake_ready
            || self.status.is_terminal()
            || self.pending_attach.is_some()
            || (self.active_attach_id.is_some() && self.status != Status::Attached)
        {
            return;
        }
        self.viewport.pending = false;
        if self.attached_session.is_some() {
            self.queue_frame(&FrameKind::ViewportResize {
                viewport: self.viewport.desired,
            });
        }
        let foreign: Vec<_> = self
            .subscriptions
            .ids(Origin::AttachResource)
            .filter(|id| self.kind_policy(id).votes_on_geometry && self.follows_global_geometry(id))
            .cloned()
            .collect();
        for terminal_id in foreign {
            self.queue_frame(&FrameKind::ResizeTerminal {
                terminal_id,
                cols: self.viewport.desired.cols,
                rows: self.viewport.desired.rows,
                cell_px: None,
            });
        }
    }

    /// Request exact cell dimensions for one subscribed terminal.
    ///
    /// Does not change the global viewport, resize another resource, or update
    /// the local grid optimistically. Zero and out-of-wire-range dimensions
    /// are rejected rather than clamped. A viewer is refused locally.
    ///
    /// `Queued` is not an acknowledgement: the server checks authority, may
    /// drop stale requests, and sends no resize receipt. Published frames are
    /// authoritative readback. The server's explicit resize bypasses window-size
    /// selection; subsequent attach/detach/viewport operations can supersede it
    /// under view-derived policies (not under the manual policy).
    pub fn resize_terminal(
        &mut self,
        terminal_id: &ResourceId,
        cols: u32,
        rows: u32,
    ) -> TerminalResizeOutcome {
        self.resize_terminal_with_cell(terminal_id, cols, rows, None)
    }

    /// Same as [`Self::resize_terminal`]. A positive `cell_px` pair is the
    /// integer cell `RESIZE_TERMINAL` reports, which is what the server
    /// divides `INPUT_MOUSE` pixels by. A missing or non-positive pair is
    /// omitted, so the server keeps its current cell size.
    pub fn resize_terminal_with_cell(
        &mut self,
        terminal_id: &ResourceId,
        cols: u32,
        rows: u32,
        cell_px: Option<(u16, u16)>,
    ) -> TerminalResizeOutcome {
        let (Ok(cols), Ok(rows)) = (u16::try_from(cols), u16::try_from(rows)) else {
            return TerminalResizeOutcome::InvalidSize;
        };
        if cols == 0 || rows == 0 {
            return TerminalResizeOutcome::InvalidSize;
        }
        if self.geometry_observer(terminal_id) {
            return TerminalResizeOutcome::Observer;
        }
        if !self.geometry_ready(terminal_id) {
            return TerminalResizeOutcome::NotReady;
        }
        let cell_px = cell_px.filter(|&(width, height)| width > 0 && height > 0);
        #[cfg(feature = "engine")]
        if let (Some(engine), Some((width, height))) = (&self.engine, cell_px) {
            let _ = engine.set_cell_pixels(terminal_id, width, height);
        }
        self.queue_frame(&FrameKind::ResizeTerminal {
            terminal_id: terminal_id.clone(),
            cols,
            rows,
            cell_px,
        });
        TerminalResizeOutcome::Queued
    }

    /// Remember the painter's cell pitch for local image geometry.
    ///
    /// [`Self::resize_terminal_with_cell`] is the settled PTY resize. It waits
    /// until the terminal is a ready, non-observer subscription and then queues
    /// `RESIZE_TERMINAL`. Kitty rows are natural pixels divided by the replica's
    /// cell height, and that division is published with the snapshot, so the
    /// settled path is too late for the first frame. This call has neither gate
    /// and sends nothing. A positive pair is stored before a replica exists and
    /// applied to each replacement, including the replica a resync publishes.
    /// A zero axis is ignored.
    #[cfg_attr(
        not(feature = "engine"),
        allow(
            clippy::missing_const_for_fn,
            reason = "the engine build locks the replica table"
        )
    )]
    pub fn set_local_cell_pixels(&self, terminal_id: &ResourceId, width: u16, height: u16) {
        #[cfg(not(feature = "engine"))]
        let _ = (self, terminal_id, width, height);
        #[cfg(feature = "engine")]
        if width > 0
            && height > 0
            && let Some(engine) = &self.engine
        {
            let _ = engine.set_cell_pixels(terminal_id, width, height);
        }
    }

    fn geometry_ready(&self, terminal_id: &ResourceId) -> bool {
        self.handshake_ready
            && !self.status.is_terminal()
            && self.terminal_is_admitted(terminal_id)
            && self.geometry_bootstrapped.contains(terminal_id)
            && self.attach_request_for_terminal(terminal_id).is_none()
            && self
                .engine
                .as_ref()
                .is_some_and(|engine| engine.input_ready(terminal_id))
    }

    fn geometry_observer(&self, terminal_id: &ResourceId) -> bool {
        self.terminal_roles
            .get(terminal_id)
            .copied()
            .or(self.options.attach_role)
            .unwrap_or_default()
            .role
            == TerminalRole::Viewer
    }

    pub(super) fn follows_global_geometry(&self, terminal_id: &ResourceId) -> bool {
        !self.geometry_observer(terminal_id)
            && !self.preserve_terminal_geometry.contains(terminal_id)
    }

    /// Subscribe without requesting a resize or joining global viewport fanout.
    ///
    /// Returns the `TerminalAttached` correlation, or zero if already admitted
    /// or not negotiated. Calling this for an existing subscription is a no-op;
    /// it does not replace that subscription's original geometry policy.
    /// Automatic clients replay this subscription after reconnect. Manually
    /// driven clients reissue their attaches; the policy survives reconnect in
    /// either case, until detach/release/close. Stream recovery also preserves it.
    ///
    /// The role comes from `ControlOptions::attach_role`. This uses only
    /// `ATTACH_RESOURCE`, which carries no viewport; a separate session `ATTACH`
    /// still has its existing viewport semantics. Use resource subscriptions
    /// without a session attach for geometry-neutral observers and duplicates.
    pub fn attach_terminal_preserving_geometry(&mut self, terminal_id: &ResourceId) -> u32 {
        if !self.handshake_ready
            || self.status.is_terminal()
            || self.terminal_is_admitted(terminal_id)
            || self.resource_kind_of(terminal_id) == phux_protocol::ResourceKind::Process
        {
            return 0;
        }
        self.preserve_terminal_geometry.insert(terminal_id.clone());
        self.attach_terminal(terminal_id)
    }

    pub(super) fn replay_preserving_subscriptions(&mut self) {
        if !self.options.automatic_lifecycle {
            return;
        }
        let terminals: Vec<_> = self.preserve_terminal_geometry.iter().cloned().collect();
        for terminal_id in terminals {
            self.attach_terminal(&terminal_id);
        }
    }

    /// Remember only successfully applied bootstrap evidence from this socket.
    pub(super) fn note_geometry_bootstraps(
        &mut self,
        changes: Vec<(usize, ResourceId, bool)>,
        outcomes: &[EngineOutcome],
    ) {
        for (index, terminal_id, ready) in changes {
            if outcomes
                .get(index)
                .is_none_or(|outcome| outcome.error.is_some())
            {
                continue;
            }
            if ready {
                self.geometry_bootstrapped.insert(terminal_id);
            } else {
                self.geometry_bootstrapped.remove(&terminal_id);
            }
        }
    }
}

pub(super) fn bootstrap_changes(events: &[EngineEvent]) -> Vec<(usize, ResourceId, bool)> {
    events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event {
            EngineEvent::Stream(FrameKind::BootstrapReady { terminal_id, .. }) => {
                Some((index, terminal_id.clone(), true))
            }
            EngineEvent::Stream(FrameKind::BootstrapBegin { terminal_id, .. })
            | EngineEvent::Closed { terminal_id, .. } => Some((index, terminal_id.clone(), false)),
            _ => None,
        })
        .collect()
}
