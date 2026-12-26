//! The client-side mirror of the attached session that server frames fold
//! into: [`SessionMirror`] owns the kernel, pane slots, layout, focus, zoom,
//! and request-correlated bookkeeping. The live loop, the
//! headless composite, and the dispatcher's test rigs each own one.

use std::collections::{HashMap, HashSet};

use phux_client_core::session::EffectBuffer as KernelEffectBuffer;
use phux_protocol::ids::{ResourceId, SessionKey};
use phux_protocol::wire::frame::SessionLifetime;
use phux_protocol::wire::info::SessionInfo;

use super::actions::{PendingSplit, PendingWindow};
use super::pane_state::{AttachKernel, EarlyExit, PaneSlot};
use super::server_frame::{AgentMetaIndex, FrameOutcome, adopt_layout};
use super::surface_leaf::{LeafBook, SurfaceLeaves};
use crate::layout::ArrangementDoc;

/// The attached session as this client mirrors it.
pub(in crate::attach) struct SessionMirror {
    /// The client-side libghostty session kernel the frames feed.
    pub(in crate::attach) engine_kernel: AttachKernel,
    /// Effects the kernel emits per ingested frame.
    pub(in crate::attach) kernel_effects: KernelEffectBuffer,
    /// Client-local pane slots, keyed by Terminal.
    pub(in crate::attach) panes: HashMap<ResourceId, PaneSlot>,
    /// Canonical shared topology/default ratios, with existing local focus/slots.
    pub(in crate::attach) workspace: ArrangementDoc,
    /// Ephemeral presentation ratios; never copied into canonical writes.
    pub(in crate::attach) geometry: crate::layout::ClientGeometry,
    /// The focused leaf, when there is one.
    pub(in crate::attach) focused_resource: Option<ResourceId>,
    /// The leaf zoomed to fill its window. Render and reflow geometry go
    /// through `ArrangementDoc::render_group(zoomed)`; a split un-zooms.
    pub(in crate::attach) zoomed: Option<ResourceId>,
    /// The attached session's name; changed only by a confirmed rename.
    pub(in crate::attach) session_name: String,
    /// The attached session's lifetime: a persistent session stays, empty if
    /// need be, after its last terminal ends; an ephemeral one ends with it.
    pub(in crate::attach) lifetime: SessionLifetime,
    /// The attached session's record key, when the server reports one; org
    /// events name sessions by key.
    pub(in crate::attach) session_key: Option<SessionKey>,
    /// Terminal-kind members of the attached session, arranged or not.
    pub(in crate::attach) members: HashSet<ResourceId>,
    /// Parked split actions awaiting their `RESOURCE_SPAWNED` reply.
    pub(in crate::attach) pending_splits: HashMap<u32, PendingSplit>,
    /// Parked `new-tab` actions awaiting their `RESOURCE_SPAWNED` reply.
    pub(in crate::attach) pending_windows: HashMap<u32, PendingWindow>,
    /// Floating plugin overlay spawns awaiting their reply, by
    /// request id, with the box title.
    pub(in crate::attach) pending_floating: HashMap<u32, String>,
    /// How terminals this client had no overlay for ended while one's reply was
    /// out: a command that ends at once exits before the reply that names its
    /// terminal.
    pub(in crate::attach) early_exits: HashMap<ResourceId, EarlyExit>,
    /// Closes this client requested; their pane-exit notice is suppressed.
    pub(in crate::attach) expected_closes: HashSet<ResourceId>,
    /// What is typed until the server answers such a close.
    pub(in crate::attach) kept_typing: super::kept_typing::KeptTyping,
    /// `request_id` -> Terminal for commands whose `TERMINAL_NOT_FOUND` is the
    /// only evidence the resource is gone, so a stale leaf can fold out.
    pub(in crate::attach) pending_resource_ops: HashMap<u32, ResourceId>,
    /// ADR-0040 `phux.agent/v1` index, read when composing window labels.
    pub(in crate::attach) agent_meta: AgentMetaIndex,
    /// Non-Terminal resources the server's graph named: placeholder leaves.
    pub(in crate::attach) leaves: LeafBook,
    /// When the panes' kitty images are next re-sent.
    pub(in crate::attach) kitty_heal: super::kitty_heal::KittyHeal,
}

impl SessionMirror {
    pub(in crate::attach) fn adopt_layout(
        &mut self,
        layout: Option<ArrangementDoc>,
        initial: bool,
    ) -> FrameOutcome {
        let outcome = adopt_layout(
            &mut self.workspace,
            &mut self.focused_resource,
            &self.panes,
            SurfaceLeaves::new(&self.engine_kernel, &self.leaves),
            layout,
            initial,
        );
        self.geometry.reconcile(&self.workspace);
        outcome
    }

    /// Members that hold no leaf in the arrangement and are not the floating
    /// overlay: terminals that keep running with no view, sorted.
    pub(in crate::attach) fn unarranged_members(&self) -> Vec<ResourceId> {
        unarranged_members(&self.members, &self.workspace, &self.panes)
    }

    /// The members `reopen-views` may show again: the session's terminals
    /// and the documents, trees, and surfaces `session` holds.
    pub(in crate::attach) fn reopenable_members(
        &self,
        session: Option<phux_protocol::ids::SessionId>,
    ) -> HashSet<ResourceId> {
        let mut members = self.members.clone();
        if let Some(session) = session {
            members.extend(self.leaves.documents_in(session));
        }
        members
    }

    /// Whether the arrangement holds `id`, shown or stacked behind another.
    pub(in crate::attach) fn arranges(&self, id: &ResourceId) -> bool {
        self.workspace.group_of(id).is_some()
    }

    /// Classifies this session's leaves: a non-Terminal one tiles a
    /// placeholder and takes no input or resize.
    pub(in crate::attach) const fn surface_leaves(&self) -> SurfaceLeaves<'_> {
        SurfaceLeaves::new(&self.engine_kernel, &self.leaves)
    }

    /// The pane that owns paint focus: the floating overlay while one is
    /// open, else the focused leaf.
    pub(in crate::attach) fn paint_focus(&self) -> Option<ResourceId> {
        super::floating::paint_focus(&self.panes, self.focused_resource.as_ref()).cloned()
    }

    /// An empty mirror around `engine_kernel`: no panes, an empty layout,
    /// nothing focused or in flight.
    pub(in crate::attach) fn new(engine_kernel: AttachKernel) -> Self {
        Self {
            engine_kernel,
            kernel_effects: KernelEffectBuffer::new(),
            panes: HashMap::new(),
            workspace: ArrangementDoc::default(),
            geometry: crate::layout::ClientGeometry::default(),
            focused_resource: None,
            zoomed: None,
            session_name: String::new(),
            lifetime: SessionLifetime::Ephemeral,
            session_key: None,
            members: HashSet::new(),
            pending_splits: HashMap::new(),
            pending_windows: HashMap::new(),
            pending_floating: HashMap::new(),
            early_exits: HashMap::new(),
            expected_closes: HashSet::new(),
            kept_typing: super::kept_typing::KeptTyping::default(),
            pending_resource_ops: HashMap::new(),
            agent_meta: AgentMetaIndex::default(),
            leaves: LeafBook::default(),
            kitty_heal: super::kitty_heal::KittyHeal::default(),
        }
    }
}

/// Whether `session` is persistent: its reported lifetime, else the legacy
/// keep-empty facet from a server that reports no lifetime.
#[must_use]
pub(in crate::attach) fn session_lifetime(session: &SessionInfo) -> SessionLifetime {
    session.lifetime.unwrap_or(if session.keep_empty {
        SessionLifetime::Persistent
    } else {
        SessionLifetime::Ephemeral
    })
}

/// `members` with no place in `workspace`, stacks included, that are not the floating
/// overlay, sorted.
pub(in crate::attach) fn unarranged_members(
    members: &HashSet<ResourceId>,
    workspace: &ArrangementDoc,
    panes: &HashMap<ResourceId, PaneSlot>,
) -> Vec<ResourceId> {
    let arranged: HashSet<ResourceId> = workspace.panes().into_iter().collect();
    let floating = super::floating::floating_pane(panes);
    let mut out: Vec<ResourceId> = members
        .iter()
        .filter(|id| !arranged.contains(*id) && Some(*id) != floating)
        .cloned()
        .collect();
    out.sort();
    out
}
