//! The attached session's arrangement record, read and written over a
//! control connection of its own.

use phux_protocol::ids::SessionId;

use super::{AttachError, Connection, Notice, RepaintAccumulator, SidebarReservation, Step};
use crate::attach::arrangement_link::ArrangementLink;
use crate::layout::ArrangementDoc;

async fn read_scoped_arrangement(
    link: &mut ArrangementLink,
    geometry: &mut crate::layout::ClientGeometry,
    drag: &mut Option<crate::attach::input_dispatch::DragGrab>,
) -> Result<(Option<ArrangementDoc>, bool), phux_client::layout_ops::LayoutOpsError> {
    let document = link.read().await?;
    let reset = link.take_geometry_reset();
    if reset {
        geometry.clear();
        *drag = None;
    }
    Ok((document, reset))
}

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
        self.arrangement = Some(ArrangementLink::lazy(dial.clone(), session));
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
        let Some(link) = self.arrangement.as_mut() else {
            return Ok(());
        };
        let session = link.session();
        let initial = !self.layout_read_complete;
        let (document, initial, geometry_reset) = match read_scoped_arrangement(
            link,
            &mut self.mirror.geometry,
            &mut self.drag,
        )
        .await
        {
            // A successful retry must also settle any edits held across the
            // failure, even when the stored layout is absent.
            Ok((document, reset)) => (
                document,
                initial || !self.deferred_arrangement_edits.is_empty(),
                reset,
            ),
            Err(err) => {
                tracing::warn!(%session, error = %err, reason = %err, "arrangement read failed");
                self.apply_notices(
                    vec![Notice::warn(format!("layout not loaded: {err}"))],
                    repaint,
                );
                // Release the bootstrap fence only. The unread link still
                // prevents healing, replaying held edits, and saving.
                (None, initial, false)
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
        let mut outcome = self.mirror.adopt_layout(document, initial);
        crate::attach::input_dispatch::DragGrab::retire_divider(&mut self.drag);
        self.plugin_sessions
            .observe_legacy_presentation(&self.mirror.workspace, &self.mirror.panes);
        self.settle_layout_outcome(&mut outcome);
        self.record_frame_focus(focused_before);
        self.fold_frame_outcome(conn, out, sidebar, outcome, prev_rects.as_ref(), repaint)
            .await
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

    /// Write `document` as the arrangement record; nothing without a link.
    /// Nothing is written before a read succeeded (a blind compare-and-swap
    /// would replace the record whole): the edit is reported unsaved.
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
            self.arrangement_read_owed = true;
            self.show_notices([Notice::warn(
                "layout not saved: the stored layout is not loaded yet".to_owned(),
            )]);
            return;
        }
        if let Err(err) = link.write(document).await {
            tracing::info!(
                %session,
                groups = document.groups.len(),
                reason = %err,
                "arrangement save refused"
            );
            self.show_notices([Notice::warn(format!("layout not saved: {err}"))]);
        } else {
            tracing::debug!(
                %session,
                groups = document.groups.len(),
                path = "arrangement",
                "arrangement save committed"
            );
        }
    }
}
