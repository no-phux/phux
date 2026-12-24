//! Exits this client was never told of, read back from an inventory.
//!
//! The server offers an event to a client whose mailbox is full only as a
//! `JOURNAL_GAP`, and an exit is an event with no successor: nothing later
//! restates it. A command that ends at once does so amid its own reply and
//! first screen, which is when the mailbox is fullest.

use phux_protocol::wire::frame::{AgentEvent, ControlAction, FrameKind, ResourceLifecycle};
use phux_protocol::wire::info::ResourceInfo;

use super::super::{AttachError, Connection, RepaintAccumulator, SidebarReservation, Step};
use crate::attach::session_mirror::SessionMirror;

/// The exit event each retained pane of `resources` owes this client: its
/// slot shows no exit, or it has none yet and may be the overlay whose spawn
/// reply is still out.
pub(super) fn missed_exits(mirror: &SessionMirror, resources: &[ResourceInfo]) -> Vec<FrameKind> {
    resources
        .iter()
        .filter_map(|info| {
            let exit = info.exit.as_ref()?;
            let missed = mirror.panes.get(&info.id).map_or_else(
                || !mirror.pending_floating.is_empty(),
                |slot| slot.exited.is_none(),
            );
            missed.then(|| FrameKind::Event {
                terminal: Some(info.id.clone()),
                event: AgentEvent::TerminalControl {
                    lifecycle: ResourceLifecycle::Exited,
                    exit_status: exit.exit_status,
                    input_holder: info.input_holder,
                    action: ControlAction::Exited,
                    actor: None,
                },
                stamp: None,
            })
        })
        .collect()
}

impl super::super::SessionLoop {
    /// Fold the exits the inventory just read turned up, as the events that
    /// were lost would have been.
    pub(in crate::attach::driver::loop_state) async fn settle_missed_exits<
        W: crate::attach::RenderSink,
    >(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        repaint: &mut RepaintAccumulator,
    ) -> Result<Option<Step>, AttachError> {
        for frame in std::mem::take(&mut self.missed_exits) {
            if let Some(exit) = self
                .apply_frame_step(conn, out, sidebar, frame, false, repaint)
                .await?
            {
                return Ok(Some(exit));
            }
        }
        Ok(None)
    }

    /// Send the inventory read a journal gap owes behind the one that just
    /// settled.
    pub(super) async fn settle_owed_inventory(
        &mut self,
        conn: &mut Connection,
    ) -> Result<(), AttachError> {
        self.peers
            .settle_owed_inventory(conn, &mut self.next_request_id)
            .await
    }
}
