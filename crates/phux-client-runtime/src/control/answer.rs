//! Answering a pane's ask: typed only into the question it names, and
//! withdrawn once delivered or once the asker is gone.

use phux_client_core::ask::parse_ask_title;
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::native_agent::questions::{CurrentQuestion, CurrentQuestions, QuestionTarget};
use phux_protocol::native_agent::{NativeRequest, NativeRequestPayload};

use super::{
    AgentEvent, Command, CommandResult, CommandValue, ControlPlane, Event, Pending, ResourceId,
};

#[derive(Debug)]
pub(super) struct HeldAsk {
    pub(super) id: String,
    pub(super) question: String,
    pub(super) suggestions: Vec<String>,
    pub(super) confirmed: bool,
    pub(super) withdraw_on_confirmation: bool,
}

impl ControlPlane {
    /// A receipt still reports delivery, but must not withdraw a later ask.
    /// The server checks only the ID, which a hook can reuse.
    pub(super) fn forget_question(&mut self, terminal: &ResourceId) {
        self.live_asks.remove(terminal);
        self.answers.retain(|_, (pane, _)| pane != terminal);
    }

    pub(super) fn confirm_question(
        &mut self,
        terminal: &ResourceId,
        id: &str,
        question: &str,
        suggestions: &[String],
    ) -> bool {
        let Some(held) = self.live_asks.get_mut(terminal) else {
            return false;
        };
        if held.id != id || held.question != question || held.suggestions != suggestions {
            return false;
        }
        held.confirmed = true;
        if std::mem::take(&mut held.withdraw_on_confirmation) {
            self.withdraw_ask(terminal, id);
        }
        true
    }

    /// Keep the question to suppress duplicate announcements, but never type an
    /// answer based on a question we may have missed seeing replaced.
    pub(super) fn invalidate_questions(&mut self) {
        self.roster.question_reads.clear();
        for ask in self.live_asks.values_mut() {
            ask.confirmed = false;
        }
        // Inventory refreshes carry live titles forward. An ask marker also
        // authorizes input, so only a fresh snapshot or retitle can restore it.
        if let Some(topology) = &mut self.topology {
            for pane in &mut topology.panes {
                forget_ask_title(&mut pane.title);
            }
            for resource in &mut topology.resources {
                if resource.kind.is_terminal() {
                    forget_ask_title(&mut resource.title);
                }
            }
        }
    }

    /// Answer the ask `question_id` names on `terminal_id`. Unlike ordinary
    /// lines, answers are never retried across connections. The live ask is
    /// the pane's ADR-0035 title sentinel when it carries one, else the id the
    /// event stream last announced (a hook-reported ask sets no title).
    /// A held question must be confirmed after a gap or reconnect. Refuse
    /// unsafe text and stale questions before journaling input. Withdraw
    /// the question on delivery or when the asker has left the foreground.
    pub fn apply_answer(&mut self, terminal_id: &ResourceId, question_id: &str, text: &str) -> u64 {
        if let Some(reason) = phux_client_core::ask::answer_text_refusal(text) {
            return self.refuse_acknowledged_input(&reason);
        }
        if !self.handshake_ready {
            return self.refuse_acknowledged_input("wait for the connection before answering");
        }
        let held = self.live_asks.get(terminal_id);
        let title = self
            .topology
            .as_ref()
            .and_then(|topology| topology.pane(terminal_id))
            .and_then(|pane| pane.title.as_deref())
            .and_then(parse_ask_title);
        let live = title
            .as_ref()
            .map(|ask| ask.id.as_str())
            .or_else(|| held.map(|ask| ask.id.as_str()));
        match live {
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
            Some(id) if held.is_some_and(|ask| ask.id == id && !ask.confirmed) => {
                return self.refuse_acknowledged_input("the pane's question is not yet confirmed");
            }
            Some(_) => {}
        }
        if self.pane_shells.contains(terminal_id) {
            self.withdraw_ask(terminal_id, question_id);
            return self.refuse_acknowledged_input(phux_client_core::ask::QUESTION_CLOSED);
        }
        self.journal_answer(terminal_id, question_id, text)
    }

    /// The journal serializes by pane and carries no question ID. A queued
    /// answer could reach a replacement when earlier input settles.
    fn journal_answer(&mut self, terminal_id: &ResourceId, question_id: &str, text: &str) -> u64 {
        if self
            .input_delivery_ids
            .values()
            .any(|(_, pane)| pane == terminal_id)
        {
            return self.refuse_acknowledged_input("wait for earlier pane input before answering");
        }
        let delivery = self.apply_line_with_trust(
            terminal_id,
            text,
            super::PasteTrust::Trusted,
            phux_client_core::input_replay::ReplayPolicy::CurrentConnection,
        );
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
        // Delivery can race the post-gap read. A replacement can reuse the ID,
        // so wait for the prompt and choices before clearing the server flag.
        if let Some(held) = self.live_asks.get_mut(terminal_id)
            && held.id == question_id
            && !held.confirmed
        {
            held.withdraw_on_confirmation = true;
            return;
        }
        self.queue_command(
            Command::ReportAsked {
                terminal_id: terminal_id.clone(),
                id: question_id.to_owned(),
                question: String::new(),
                suggestions: Vec::new(),
                elapsed_seconds: None,
                resource: None,
            },
            Pending::Call(None),
        );
    }
}

fn forget_ask_title(title: &mut Option<String>) {
    if title.as_deref().and_then(parse_ask_title).is_some() {
        *title = None;
    }
}

impl ControlPlane {
    /// Any present value means asked. Only deletion retracts the question.
    pub(super) fn asked_state(
        &mut self,
        terminal_id: ResourceId,
        asked: bool,
        live: bool,
    ) -> Event {
        if !asked {
            self.roster.question_reads.remove(&terminal_id);
            self.forget_question(&terminal_id);
        } else if !live
            || self
                .live_asks
                .get(&terminal_id)
                .is_none_or(|ask| !ask.confirmed)
        {
            self.read_current_question(&terminal_id);
        }
        Event::AgentAskedState { terminal_id, asked }
    }

    /// A pane is asking but this connection never heard the question (it was
    /// asked before the connection started, or replaced the one held during a
    /// gap): read the pane's current question, the read `phux agent questions`
    /// makes. The reply lands as the asked event would have. Nothing on a
    /// server without it.
    fn read_current_question(&mut self, terminal_id: &ResourceId) {
        let supported = (self.server.as_ref())
            .is_some_and(|server| server.has_ext(ServerFeatureExt::CurrentQuestions));
        if !supported || self.roster.question_reads.contains_key(terminal_id) {
            return;
        }
        let Ok(request) = NativeRequestPayload::new(NativeRequest::CurrentQuestions {
            target: QuestionTarget::Handle {
                resource: terminal_id.clone(),
            },
        }) else {
            return;
        };
        let request_id = self.queue_command(
            Command::NativeAgent { request },
            Pending::CurrentQuestion(terminal_id.clone()),
        );
        self.roster
            .question_reads
            .insert(terminal_id.clone(), request_id);
    }

    /// The pane's current question, announced unless this connection already
    /// holds that very question (a live asked event announced it).
    pub(super) fn resolve_current_question(
        &mut self,
        request_id: u32,
        terminal_id: ResourceId,
        result: CommandResult,
    ) {
        if self.roster.question_reads.get(&terminal_id) != Some(&request_id) {
            return;
        }
        self.roster.question_reads.remove(&terminal_id);
        let CommandResult::OkWith(CommandValue::Json(json)) = result else {
            return;
        };
        let Ok(current) = serde_json::from_str::<CurrentQuestions>(&json) else {
            return;
        };
        for item in current.questions {
            let CurrentQuestion::PtyEvidence {
                id,
                question,
                suggestions,
                resource,
                ..
            } = item
            else {
                continue;
            };
            // Hooks may omit or reuse an ID. Match what the user sees.
            if self.confirm_question(&terminal_id, &id, &question, &suggestions) {
                return;
            }
            self.fold_agent_event(
                terminal_id,
                AgentEvent::Asked {
                    id,
                    question,
                    suggestions,
                    elapsed_seconds: None,
                    resource,
                },
            );
            return;
        }
    }
}
