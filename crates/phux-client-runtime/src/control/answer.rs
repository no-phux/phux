//! Answering a pane's ask: typed only into the question it names, and
//! withdrawn once delivered or once the asker is gone.

use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::native_agent::questions::{CurrentQuestion, CurrentQuestions, QuestionTarget};
use phux_protocol::native_agent::{NativeRequest, NativeRequestPayload};

use super::{AgentEvent, Command, CommandResult, CommandValue, ControlPlane, Pending, ResourceId};

impl ControlPlane {
    /// Answer the ask `question_id` names on `terminal_id`: [`Self::apply_line`]
    /// behind the staleness gate `phux agent answer` applies. The live ask is
    /// the pane's ADR-0035 title sentinel when it carries one, else the id the
    /// event stream last announced (a hook-reported ask sets no title).
    /// Nothing is typed when the pane is not asking, is asking something
    /// else, its own shell has the foreground again and is not reading a
    /// line (the asker is gone, and the question is withdrawn), or the text is unsafe to type as one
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
                return self.refuse_acknowledged_input("the pane is asking something else now");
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
        self.queue_command(
            Command::ReportAsked {
                terminal_id: terminal_id.clone(),
                id: question_id.to_owned(),
                question: String::new(),
                suggestions: Vec::new(),
                elapsed_seconds: None,
            },
            Pending::Call(None),
        );
    }
}

impl ControlPlane {
    /// A pane is asking but this connection never heard the question (it was
    /// asked before the connection started, or replaced the one held during a
    /// gap): read the pane's current question, the read `phux agent questions`
    /// makes. The reply lands as the asked event would have. Nothing on a
    /// server without it.
    pub(super) fn read_current_question(&mut self, terminal_id: &ResourceId) {
        let supported = (self.server.as_ref())
            .is_some_and(|server| server.has_ext(ServerFeatureExt::CurrentQuestions));
        let in_flight = self.pending.values().any(
            |pending| matches!(pending, Pending::CurrentQuestion(pane) if pane == terminal_id),
        );
        if !supported || in_flight {
            return;
        }
        let Ok(request) = NativeRequestPayload::new(NativeRequest::CurrentQuestions {
            target: QuestionTarget::Handle {
                resource: terminal_id.clone(),
            },
        }) else {
            return;
        };
        self.queue_command(
            Command::NativeAgent { request },
            Pending::CurrentQuestion(terminal_id.clone()),
        );
    }

    /// The pane's current question, announced unless this connection already
    /// holds that very question (a live asked event announced it).
    pub(super) fn resolve_current_question(
        &mut self,
        terminal_id: ResourceId,
        result: CommandResult,
    ) {
        let CommandResult::OkWith(CommandValue::Json(json)) = result else {
            return;
        };
        let asked = serde_json::from_str::<CurrentQuestions>(&json)
            .ok()
            .and_then(|current| {
                current
                    .questions
                    .into_iter()
                    .find_map(|question| match question {
                        CurrentQuestion::PtyEvidence {
                            id,
                            question,
                            suggestions,
                            ..
                        } => Some(AgentEvent::Asked {
                            id,
                            question,
                            suggestions,
                            elapsed_seconds: None,
                        }),
                        CurrentQuestion::Provider { .. } => None,
                    })
            });
        if let Some(event) = asked
            && !matches!(&event, AgentEvent::Asked { id, .. }
                if self.live_asks.get(&terminal_id) == Some(id))
        {
            self.fold_agent_event(terminal_id, event);
        }
    }
}
