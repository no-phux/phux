//! `FrameOutcome` — the follow-up a handled frame asks of the driver —
//! and the small labeling helpers the handler logs and notices with.

use phux_protocol::ids::{ClientId, ResourceId, SessionId, SessionKey};
use phux_protocol::wire::frame::FrameKind;
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, WindowInfo};
use phux_protocol::{BootstrapId, StreamId};

use crate::attach::outcome::AttachEnd;
use crate::attach::paint::StatusBarPaint;
use crate::render::chrome::status_bar::Notice;

/// A `phux.session.project/v1` broadcast. The driver joins the name to a session id.
pub(in crate::attach) fn project_tag_outcome(value: Option<&[u8]>) -> FrameOutcome {
    let project_tag = match value.and_then(phux_protocol::wire::frame::decode_session_project) {
        Some((name, project)) => ProjectTagFrame::Set {
            name: name.to_owned(),
            project: project.to_owned(),
        },
        None => ProjectTagFrame::Cleared,
    };
    FrameOutcome {
        project_tag,
        chrome_dirty: true,
        ..FrameOutcome::default()
    }
}

/// What one frame did to the stored `phux.session.project/v1` tag. `Absent`
/// (the default) leaves the picker alone; a tombstone is `Cleared`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::attach) enum ProjectTagFrame {
    /// This frame did not mention the project tag.
    #[default]
    Absent,
    /// The stored tag was removed or could not be decoded.
    Cleared,
    /// The stored tag now names one session.
    Set { name: String, project: String },
}

/// Outcome of processing one server frame: the async follow-ups the driver
/// owes, decided synchronously by [`handle_server_frame`].
#[allow(
    clippy::struct_excessive_bools,
    reason = "parallel server-frame outcome flags; refactor into bitset would obscure callers"
)]
#[derive(Debug, Clone, Default)]
pub(in crate::attach) struct FrameOutcome {
    /// Terminal whose authoritative output changed and still needs to become
    /// visible before an acknowledged-input ambiguity fence may clear.
    pub(in crate::attach) authoritative_damage: Vec<ResourceId>,
    /// Damaged Terminal this frame actually painted while it was focused.
    pub(in crate::attach) painted_output: Option<ResourceId>,
    /// End the loop: `DETACHED`, or the last pane closed (consumer-owned
    /// detach policy).
    pub(in crate::attach) exit: bool,
    /// Why the loop is exiting: `LastPaneClosed` with the dead pane's status,
    /// or `Detached` with the server's reason. `None` folds to a reason-less
    /// [`AttachEnd::Detached`].
    pub(in crate::attach) exit_reason: Option<AttachEnd>,
    /// The layout just read was not adopted: this client still shows its own
    /// stand-in, which is not an edit of what was read.
    pub(in crate::attach) layout_discarded: bool,
    /// ATTACHED landed: read the session's arrangement record.
    pub(in crate::attach) subscribe_layout: bool,
    /// A `phux.agent/v1` push for a Terminal outside our pane set, kept out
    /// of the local index (whose sweep would evict it).
    pub(in crate::attach) foreign_agent: Option<(ResourceId, Option<Vec<u8>>)>,
    /// An ADR-0035 `Asked` event for a Terminal outside this
    /// client's pane set — a peer agent is blocked on a human.
    pub(in crate::attach) foreign_attention: Option<ResourceId>,
    /// The question that `Asked` carried, when it said one.
    pub(in crate::attach) foreign_question: Option<String>,
    /// The asked flag cleared for a foreign Terminal.
    pub(in crate::attach) foreign_attention_clear: Option<ResourceId>,
    /// A spawn/close of a Terminal this client does not hold: re-sweep the
    /// peer pane set.
    pub(in crate::attach) foreign_pane_set_dirty: bool,
    /// Repaint the whole composition (layout replaced, or READY damage). A
    /// repaint signal only; see [`Self::layout_get_answered`].
    pub(in crate::attach) layout_replaced: bool,
    /// The initial arrangement read settled (adopted, or nothing stored);
    /// releases the write fence. Kept apart from `layout_replaced`,
    /// which READY damage also raises: sharing it once dropped the real reply.
    pub(in crate::attach) layout_get_answered: bool,
    /// Discovered layout leaves or admitted agent children needing a stream.
    pub(in crate::attach) attach_panes: Vec<ResourceId>,
    /// Windows/splits for satellite panes just spawned through the hub; each
    /// opens or applies only when its `ATTACH_RESOURCE` succeeds.
    pub(in crate::attach) adopt_spawned: Vec<crate::attach::actions::ParkedAdopt>,
    /// Spawned satellite panes whose attach was refused and that nothing
    /// references: best-effort `KILL_RESOURCE` through the hub.
    pub(in crate::attach) kill_orphans: Vec<ResourceId>,
    /// Bound spawned satellite panes stranded by an unreachable satellite,
    /// retried once via `KILL_RESOURCE_IF` when it answers again.
    pub(in crate::attach) unreachable_strays: Vec<phux_client::conditional_kill::BoundResource>,
    /// A locally originated layout change: write the arrangement record.
    pub(in crate::attach) emit_set_metadata: bool,
    /// A persistent session's last arranged terminal closed with no member
    /// left running; delete the stored layout.
    pub(in crate::attach) clear_layout: bool,
    /// The attached session's arrangement record changed on the server:
    /// read it again (`ORGANIZATION` servers only).
    pub(in crate::attach) arrangement_changed: bool,
    /// A resource's process started. One the arrangement places but could
    /// not show, because it had ended, can be shown now.
    pub(in crate::attach) resource_started: Option<phux_protocol::ids::ResourceKey>,
    /// Another session's arrangement record changed on the server: read it
    /// again for the peer caches (`ORGANIZATION` servers only).
    pub(in crate::attach) peer_arrangement_changed: Option<SessionKey>,
    /// Journaled events were lost (`JOURNAL_GAP`): re-read
    /// the arrangements and the session list instead of trusting the caches.
    pub(in crate::attach) organization_resync: bool,
    /// The attached session's membership changed on the server: recompute
    /// its members from a fresh inventory.
    pub(in crate::attach) members_dirty: bool,
    /// A close/spawn changed survivors' sizes: diff against the pre-frame
    /// rects and `RESIZE_TERMINAL` each changed leaf. Set only by those arms.
    pub(in crate::attach) reflow_panes: bool,
    /// A floating overlay opened; `RESIZE_TERMINAL` it to its box.
    pub(in crate::attach) size_floating: bool,
    /// Exact cumulative `StateSync` acknowledgement emitted by the session kernel.
    pub(in crate::attach) ack: Option<(ResourceId, StreamId, BootstrapId, u64)>,
    /// The engine rejected a generation: re-ATTACH while the frozen replica
    /// stays visible.
    pub(in crate::attach) resync_required: bool,
    /// Pull the next opaque native history page after READY or a prior page.
    pub(in crate::attach) history_request:
        Option<(ResourceId, StreamId, BootstrapId, bytes::Bytes, u32, u32)>,
    /// A `DIRECTORY_LISTING` reply for the driver to match.
    pub(in crate::attach) directory_listing:
        Option<(u32, phux_protocol::wire::frame::DirectoryListingResult)>,
    /// Latest host path discovery reply, correlated by the driver.
    pub(in crate::attach) path_results: Option<(u32, phux_protocol::wire::frame::PathQueryResult)>,
    /// ATTACHED's session graph, for the session picker.
    pub(in crate::attach) sessions: Option<(Vec<SessionInfo>, SessionId)>,
    /// ATTACHED's windows and resources, so the Agents list can name panes in
    /// sessions with no persisted layout.
    pub(in crate::attach) inventory: Option<(Vec<WindowInfo>, Vec<ResourceInfo>)>,
    /// This client's `ClientId` from ATTACHED.
    pub(in crate::attach) own_client_id: Option<ClientId>,
    /// Repaint the chrome though no grid changed: a lease/lifecycle/attention
    /// event, or applied bytes that moved the pane's OSC title.
    pub(in crate::attach) chrome_dirty: bool,
    /// Redraw the visible panes in place: a letterbox note changed.
    pub(in crate::attach) panes_dirty: bool,
    /// A `phux.agent/v1` record changed.
    pub(in crate::attach) agent_meta_changed: bool,
    /// The Terminal a local agent record applied to, even when identical, for
    /// the review index.
    pub(in crate::attach) agent_meta_terminal: Option<ResourceId>,
    /// A note a program posted for a pane, to toast.
    pub(in crate::attach) note: Option<crate::attach::jobs::Toast>,
    /// A warn or error note, for a notification when its pane is out of
    /// sight.
    pub(in crate::attach) note_alert: Option<(ResourceId, crate::attach::notify::Note)>,
    /// ATTACHED's per-pane cwds, for the sidebar branch line.
    pub(in crate::attach) pane_cwds: Vec<(ResourceId, String)>,
    /// The config-reload doorbell rang.
    pub(in crate::attach) config_reload: bool,
    /// A `SESSION_RENAMED` event: the session's key and new name.
    pub(in crate::attach) session_renamed: Option<(SessionKey, String)>,
    /// A `SESSION_PROJECT_SET` event: the session's key and its new project
    /// label (`None` cleared it).
    pub(in crate::attach) session_project_set: Option<(SessionKey, Option<String>)>,
    /// A `phux.session.project/v1` write. `Absent` means this frame did not speak.
    pub(in crate::attach) project_tag: ProjectTagFrame,
    /// A `phux.session-order/v1` write, decoded (a delete is empty); `None`
    /// means this frame did not speak.
    pub(in crate::attach) session_order: Option<Vec<SessionKey>>,
    /// Transient status-bar notices raised by this frame.
    pub(in crate::attach) notices: Vec<Notice>,
    /// A status-bar paint completed while handling this frame. Used to commit
    /// attach onboarding only after its notice reaches the render sink.
    pub(in crate::attach) status_bar_painted: StatusBarPaint,
    /// OSC 52 writes this frame's live output raised, by pane;
    /// the driver applies `defaults.clipboard-write`.
    pub(in crate::attach) clipboard_writes:
        Vec<(ResourceId, phux_client_core::engine::ClipboardText)>,
    /// OSC 52 reads this frame's live output raised, by pane; the driver
    /// applies `defaults.clipboard-read`.
    pub(in crate::attach) clipboard_reads:
        Vec<(ResourceId, phux_client_core::engine::ClipboardSelection)>,
    /// A pane's `phux clipboard paste`, decided like its OSC 52 read but
    /// told why when refused.
    pub(in crate::attach) clipboard_paste: Option<ResourceId>,
    /// A link a pane asks to open here: the pane, the request and the link.
    pub(in crate::attach) open_url: Option<(ResourceId, u64, String)>,
}

/// Payload-free label for the dispatch span's `kind` field.
pub(super) const fn frame_kind_label(frame: &FrameKind) -> &'static str {
    match frame {
        FrameKind::Attached { .. } => "attached",
        FrameKind::BootstrapBegin { .. } => "bootstrap_begin",
        FrameKind::BootstrapChunk { .. } => "bootstrap_chunk",
        FrameKind::BootstrapReady { .. } => "bootstrap_ready",
        FrameKind::HistoryPage { .. } => "history_page",
        FrameKind::HistoryTombstone { .. } => "history_tombstone",
        FrameKind::HistoryRejected { .. } => "history_rejected",
        FrameKind::BootstrapTombstone { .. } => "bootstrap_tombstone",
        FrameKind::AttachReady { .. } => "attach_ready",
        FrameKind::ResourceOutput { .. } => "terminal_output",
        FrameKind::Detached { .. } => "detached",
        FrameKind::Bell { .. } => "bell",
        FrameKind::MetadataValue { .. } => "metadata_value",
        FrameKind::MetadataChanged { .. } => "metadata_changed",
        FrameKind::DirectoryListing { .. } => "directory_listing",
        FrameKind::PathResults { .. } => "path_results",
        FrameKind::ResourceSpawned { .. } => "terminal_spawned",
        FrameKind::ResourceClosed { .. } => "terminal_closed",
        _ => "other",
    }
}

/// Text for the focused pane's input-authority notice; the status badge
/// says whose wheel it is.
pub(super) fn input_authority_notice(holder: Option<ClientId>) -> String {
    holder.map_or_else(
        || "input: wheel released".to_owned(),
        |_| "input: wheel taken".to_owned(),
    )
}

/// A pane's name in a notice: `pane N`, or `pane host/N` for a satellite.
pub(in crate::attach) fn pane_label(id: &ResourceId) -> String {
    match id {
        ResourceId::Local { id } => format!("pane {id}"),
        ResourceId::Satellite { host, id } => format!("pane {host}/{id}"),
    }
}
