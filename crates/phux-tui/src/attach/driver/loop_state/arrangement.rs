//! The attached session's arrangement record, read and written over a
//! control connection of its own.

use phux_client::layout_ops::LayoutOpsError;
use phux_protocol::ids::SessionId;

use super::{AttachError, Connection, Notice, RepaintAccumulator, SidebarReservation, Step};
use crate::attach::arrangement_link::ArrangementLink;
use crate::attach::input_dispatch::DeferredArrangementEdit;
use crate::layout::ArrangementDoc;

/// How long the attach's first arrangement read may keep every pane
/// unsized. A local control door answers well inside it, and its answer
/// then sizes each pane once.
const FIRST_READ_SIZING_DEADLINE: std::time::Duration = std::time::Duration::from_millis(500);

impl super::SessionLoop {
    /// A failed control read is not an authoritative absent layout.
    pub(super) fn arrangement_unloaded(&self) -> bool {
        self.arrangement.as_ref().is_some_and(|link| !link.loaded())
    }

    /// Open the arrangement link for `session` on the control dial. It
    /// connects on its first read, so a failure is a failed read.
    pub(super) fn open_arrangement_link(&mut self, session: SessionId) {
        self.mirror.geometry.clear();
        self.drag = None;
        self.arrangement = None;
        self.peer_reader = None;
        let Some(dial) = self.control_dial.as_deref() else {
            return;
        };
        let mut link = ArrangementLink::lazy(dial.clone(), session);
        link.stand_in(&self.mirror.workspace);
        self.arrangement = Some(link);
        // Peers' records are read off the loop on their own connection.
        self.peer_reader = Some(crate::attach::peer_arrangements::PeerReader::spawn(
            dial.clone(),
            session,
        ));
        self.arrangement_read_owed = true;
    }

    /// Settle the initial read, or apply a subsequent arrangement change.
    pub(super) async fn settle_arrangement_read<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        repaint: &mut RepaintAccumulator,
    ) -> Result<(), AttachError> {
        if !std::mem::take(&mut self.arrangement_read_owed) {
            return Ok(());
        }
        let prev_rects = self.leaf_rects(sidebar);
        // Out of `self` for the read, so a slow one can size meanwhile.
        let Some(mut link) = self.arrangement.take() else {
            return Ok(());
        };
        let session = link.session();
        let initial = !self.layout_read_complete;
        let first_load = !link.loaded();
        let read = self
            .read_within_sizing_deadline(conn, sidebar, &mut link, initial)
            .await;
        let geometry_reset = matches!(read, Ok(Ok(_))) && link.take_geometry_reset();
        self.arrangement = Some(link);
        if geometry_reset {
            self.mirror.geometry.clear();
            self.drag = None;
        }
        let (document, initial) = match read? {
            // A successful retry must also settle any edits held across the
            // failure, even when the stored layout is absent.
            Ok(document) => {
                let initial = initial || !self.deferred_arrangement_edits.is_empty();
                // The first layout this link loads names windows nothing
                // sized while the read was failing: owe them a full pass.
                self.bind_reflow_owed |= first_load && !initial && document.is_some();
                (document, initial)
            }
            Err(err) => {
                tracing::warn!(%session, error = %err, reason = %err, "arrangement read failed");
                self.apply_notices(
                    vec![Notice::warn(format!("layout not loaded: {err}"))],
                    repaint,
                );
                // Release the bootstrap fence only. The unread link still
                // prevents healing, replaying held edits, and saving. Held
                // edits need a read that works, so ask again; without any, a
                // failed read does not spin.
                self.arrangement_read_owed = !self.deferred_arrangement_edits.is_empty();
                (None, initial)
            }
        };
        if let Some(placement) = self
            .arrangement
            .as_ref()
            .and_then(|link| link.action_placement(conn))
        {
            for (id, title) in placement.pane_titles() {
                if let Some(slot) = self.mirror.panes.get_mut(id)
                    && &slot.user_title != title
                {
                    slot.user_title.clone_from(title);
                    repaint.raise_full();
                }
            }
        }
        if document.is_none() && !initial {
            if geometry_reset {
                if let Some(previous) = prev_rects.as_ref() {
                    self.emit_reflow_resizes(conn, previous, sidebar).await?;
                }
                repaint.raise_full();
            }
            return Ok(());
        }
        let focused_before = self.mirror.focused_resource.clone();
        // Only the attach's own first read may be set aside. A retry that
        // settles held edits is adopted, whatever it names.
        let mut outcome = (self.mirror).adopt_layout(document, !self.layout_read_complete);
        outcome.layout_get_answered |= initial;
        if outcome.layout_discarded
            && let Some(link) = self.arrangement.as_mut()
        {
            link.stand_in(&self.mirror.workspace);
        }
        crate::attach::input_dispatch::DragGrab::retire_divider(&mut self.drag);
        self.plugin_sessions
            .observe_legacy_presentation(&self.mirror.workspace, &self.mirror.panes);
        self.settle_layout_outcome(&mut outcome);
        self.record_frame_focus(focused_before);
        self.fold_frame_outcome(conn, out, sidebar, outcome, prev_rects.as_ref(), repaint)
            .await
    }

    /// Read `link`. The attach's first read holds back every pane's size
    /// (see `sizing_awaits_first_read`), so one that outlasts
    /// [`FIRST_READ_SIZING_DEADLINE`] sizes the fallback this client shows
    /// meanwhile; the answer sizes the real layout when it lands. A slow
    /// control door then costs a second resize, never an unsized session.
    async fn read_within_sizing_deadline(
        &mut self,
        conn: &mut Connection,
        sidebar: Option<SidebarReservation>,
        link: &mut ArrangementLink,
        initial: bool,
    ) -> Result<Result<Option<ArrangementDoc>, LayoutOpsError>, AttachError> {
        let read = link.read();
        if !initial {
            return Ok(read.await);
        }
        tokio::pin!(read);
        if let Ok(answer) = tokio::time::timeout(FIRST_READ_SIZING_DEADLINE, &mut read).await {
            return Ok(answer);
        }
        tracing::info!("arrangement read is slow; sizing the bootstrap pane meanwhile");
        self.size_workspace_panes(conn, sidebar).await?;
        Ok(read.await)
    }

    /// Hand the peer arrangement reads a sweep or an `ARRANGEMENT_CHANGED`
    /// owes to the peer reader, which retries a failed read itself; nothing
    /// to do without a reader.
    pub(super) fn request_peer_arrangement_reads(&mut self) {
        let Some(reader) = self.peer_reader.as_ref() else {
            return;
        };
        reader.request(std::mem::take(&mut self.peers.arrangement_reads_owed));
    }

    /// A peer read finished: fold it into the peer caches and re-sync the
    /// peer agent watches, then repaint what they feed.
    pub(super) async fn on_peer_reads_done<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        done: crate::attach::peer_arrangements::PeerReadDone,
    ) -> Result<Step, AttachError> {
        use crate::attach::peer_arrangements::PeerReads;
        self.peers
            .apply_arrangement_reads(done.reads, done.asked == PeerReads::All);
        self.reconcile_peer_agents(conn).await?;
        self.peer_presentation.chrome_dirty = true;
        let mut repaint = RepaintAccumulator::default();
        repaint.raise_fleet();
        self.drain_repaint(out, sidebar, &mut repaint);
        Ok(Step::Continue)
    }

    /// Save `document`'s changes to the arrangement record; nothing without a
    /// link. Nothing is written before a read succeeded (there is nothing to
    /// tell this client's changes from): the edit is reported unsaved. An
    /// edit of a tab another client just changed is not saved either
    /// ([`Self::save_after_the_next_read`]).
    pub(super) async fn write_arrangement(&mut self, document: &ArrangementDoc) {
        let Some(link) = self.arrangement.as_mut() else {
            return;
        };
        let session = link.session();
        if !link.loaded() {
            tracing::info!(
                %session,
                groups = document.groups.len(),
                reason = "layout not loaded",
                "arrangement save refused"
            );
            self.save_after_the_next_read(document, "the stored layout is not loaded yet");
            return;
        }
        if let Err(err) = link.write(document).await {
            tracing::info!(
                %session,
                groups = document.groups.len(),
                reason = %err,
                "arrangement save refused"
            );
            if matches!(err, LayoutOpsError::Overlap(_)) {
                self.save_after_the_next_read(document, &err.to_string());
            } else {
                self.show_notices([Notice::warn(format!("layout not saved: {err}"))]);
            }
        } else {
            tracing::debug!(
                %session,
                groups = document.groups.len(),
                path = "arrangement",
                "arrangement save committed"
            );
        }
    }

    /// `document` was not saved, for `reason`: read the stored layout and show
    /// that. A pane this client opened since it last matched would be in no
    /// tab there, so it gets one of its own.
    fn save_after_the_next_read(&mut self, document: &ArrangementDoc, reason: &str) {
        self.arrangement_read_owed = true;
        let opened = (self.arrangement.as_ref()).map_or_default(|link| link.placed_since(document));
        let mut said = format!("layout not saved: {reason}");
        if !opened.is_empty() {
            said.push_str("; the new pane gets its own tab");
        }
        for pane in opened {
            let place = DeferredArrangementEdit::Place { pane };
            if !self.deferred_arrangement_edits.contains(&place) {
                self.deferred_arrangement_edits.push(place);
            }
        }
        self.show_notices([Notice::warn(said)]);
    }
}
