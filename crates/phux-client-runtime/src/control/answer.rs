//! Answering a pane's ask: typed only into the question it names, and
//! withdrawn once delivered or once the asker is gone.

use super::{ControlPlane, FrameKind, Pending, ResourceId};

impl ControlPlane {
    /// Answer the ask `question_id` names on `terminal_id`: [`Self::apply_line`]
    /// behind the staleness gate `phux agent answer` applies. The live ask is
    /// the pane's ADR-0035 title sentinel when it carries one, else the id the
    /// event stream last announced (a hook-reported ask sets no title).
    /// Nothing is typed when the pane is not asking, is asking something
    /// else, its own shell has the foreground again (the asker is gone, and
    /// the question is withdrawn), or the text is unsafe to type as one
    /// line; the refusal names which, as the acknowledged receipt. A
    /// delivered answer withdraws its question.
    pub fn apply_answer(&mut self, terminal_id: &ResourceId, question_id: &str, text: &str) -> u64 {
        if let Some(reason) = phux_client_core::ask::answer_text_refusal(text) {
            return self.refuse_acknowledged_input(&reason);
        }
        let live = self
            .topology
            .as_ref()
            .and_then(|topology| topology.pane(terminal_id))
            .and_then(|pane| pane.title.as_deref())
            .and_then(phux_client_core::ask::parse_ask_title)
            .map_or_else(
                || self.live_asks.get(terminal_id).cloned(),
                |marker| Some(marker.id),
            );
        match live.as_deref() {
            None => {
                return self.refuse_acknowledged_input("the pane is not asking anything");
            }
            Some("") => {
                return self.refuse_acknowledged_input(
                    "the pane's ask carries no id, so an answer cannot be correlated to it",
                );
            }
            Some(id) if id != question_id => {
                return self.refuse_acknowledged_input(
                    "the pane has moved on to another question; re-read the live ask",
                );
            }
            Some(_) => {}
        }
        if self.pane_shells.contains(terminal_id) {
            self.withdraw_ask(terminal_id, question_id);
            return self.refuse_acknowledged_input(phux_client_core::ask::QUESTION_CLOSED);
        }
        let delivery = self.apply_line(terminal_id, text);
        if self
            .input_delivery_ids
            .values()
            .any(|(id, _)| *id == delivery)
        {
            (self.answers).insert(delivery, (terminal_id.clone(), question_id.to_owned()));
        }
        delivery
    }

    /// Withdraw the reported question `question_id` (`REPORT_ASKED` with no
    /// question): the server clears the pane's asked flag unless another
    /// question took its place. A title ask closes itself; this is a no-op
    /// for it. The reply resolves nothing.
    pub(super) fn withdraw_ask(&mut self, terminal_id: &ResourceId, question_id: &str) {
        let request_id = self.next_request_id();
        self.pending.insert(request_id, Pending::Call);
        self.queue_frame(&FrameKind::Command {
            request_id,
            command: phux_protocol::wire::frame::Command::ReportAsked {
                terminal_id: terminal_id.clone(),
                id: question_id.to_owned(),
                question: String::new(),
                suggestions: Vec::new(),
                elapsed_seconds: None,
            },
        });
    }
}
