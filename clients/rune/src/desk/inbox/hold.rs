//! Take back an answer: one given in the Inbox or a question card waits
//! `[rune] answer-hold-ms` (1.5 s unless set) in this window, its card
//! counting down beside Undo (Esc on a desktop). Undone, nothing reaches
//! the server; otherwise it leaves through the path it always took, so
//! receipts, drafts and unknown outcomes read as before.

use std::time::Duration;

use phux_client_runtime::approvals::Decision;
use phux_protocol::ids::{ApprovalId, ResourceId};
use rune::Tx;
use serde_json::Value;

use super::Answer;
use crate::desk::questions::{CLOSED, ON_ITS_WAY, Owner, Widget, response};
use crate::desk::{Desk, NoticeKind};
use crate::inbox::Item;

const DEFAULT_MS: u64 = 1500;
const MAX_MS: u64 = 10_000;
/// How often a held answer's countdown redraws, in seconds.
const STEP: f64 = 0.1;

/// What a held answer sends when its time is up.
#[derive(Debug, Clone)]
pub enum Send {
    /// Typed into the asking terminal (a reply or a suggestion).
    Reply {
        terminal: ResourceId,
        question: String,
        text: String,
    },
    /// A held action's approval or denial.
    Decide { id: String, decision: Decision },
    /// An ACP question's response, sent from the control keyed `from`.
    Question {
        owner: Owner,
        response: Value,
        from: Option<String>,
    },
}

impl Send {
    /// Whether both answer the same question: then the newer replaces it.
    fn same_question(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Reply {
                    terminal, question, ..
                },
                Self::Reply {
                    terminal: t,
                    question: q,
                    ..
                },
            ) => terminal == t && question == q,
            (Self::Decide { id, .. }, Self::Decide { id: other, .. }) => id == other,
            (Self::Question { owner, .. }, Self::Question { owner: other, .. }) => owner == other,
            _ => false,
        }
    }
}

/// An answer waiting out its hold.
#[derive(Debug)]
pub struct Held {
    pub send: Send,
    /// The window clock it sends at.
    pub until: f64,
}

impl Desk {
    /// Answer `question` with `text`, once its hold is up.
    pub fn answer(&mut self, terminal: &ResourceId, question: &str, text: &str) {
        if self.connection.client.is_none() || self.answering(terminal) {
            return;
        }
        self.hold_answer(Send::Reply {
            terminal: terminal.clone(),
            question: question.to_owned(),
            text: text.to_owned(),
        });
    }

    /// Decide a held action, once the answer's hold is up.
    pub fn decide(&mut self, id: &str, decision: Decision) {
        let id = id.to_owned();
        self.hold_answer(Send::Decide { id, decision });
    }

    /// Answer the captured owner's question: with `response` from its
    /// button, or with what its draft holds, which its Submit sends.
    pub fn answer_question(&mut self, owner: &Owner, response: Option<Value>) {
        let submit = response
            .is_none()
            .then(|| owner.widget(Widget::Action("submit")));
        self.answer_from(owner, response, submit);
    }

    /// [`Self::answer_question`] from the control keyed `from`, which says
    /// the answer is on its way until the agent takes it. A draft is read
    /// now, so what waits out the hold is what was pressed, and a draft
    /// that can't be sent says so at once.
    pub fn answer_from(&mut self, owner: &Owner, response: Option<Value>, from: Option<String>) {
        let questions = &self.inbox.questions;
        let response = if questions.status.contains_key(owner) {
            Err(ON_ITS_WAY.to_owned())
        } else {
            response.map_or_else(
                || {
                    (questions.draft(owner).ok_or_else(|| CLOSED.to_owned()))
                        .and_then(response::build)
                },
                Ok,
            )
        };
        match response {
            Ok(response) => self.hold_answer(Send::Question {
                owner: owner.clone(),
                response,
                from,
            }),
            Err(error) => {
                self.inbox.questions.error.insert(owner.clone(), error);
            }
        }
    }

    /// How long an answer waits before it is sent, in seconds; 0 is off.
    pub fn answer_hold_secs(&self) -> f64 {
        let ms = self.file.answer_hold_ms.unwrap_or(DEFAULT_MS).min(MAX_MS);
        Duration::from_millis(ms).as_secs_f64()
    }

    /// Hold `send` for its time, or send it now with the hold off. Another
    /// question's held answer goes now; this question's is replaced.
    pub(in crate::desk) fn hold_answer(&mut self, send: Send) {
        let other = self.inbox.held.take_if(|h| !h.send.same_question(&send));
        if let Some(other) = other {
            self.dispatch(other.send);
        }
        let secs = self.answer_hold_secs();
        if secs <= 0.0 {
            self.inbox.held = None;
            return self.dispatch(send);
        }
        let until = self.clock + secs;
        self.inbox.held = Some(Held { send, until });
        // A press has no `Tx`: the next poll times the countdown.
        if let Some(waker) = &self.waker {
            waker();
        }
    }

    /// The held answer `which` picks, if one waits, and its seconds left.
    pub fn held_answer(&self, which: impl Fn(&Send) -> bool) -> Option<(&Send, f64)> {
        let held = self.inbox.held.as_ref().filter(|held| which(&held.send))?;
        Some((&held.send, (held.until - self.clock).max(0.0)))
    }

    /// Undo: the held answer goes, unsent. False when none waits.
    pub fn undo_held_answer(&mut self) -> bool {
        self.inbox.held.take().is_some()
    }

    /// Send the held answer now: its time is up, or the window is going.
    pub fn send_held_answer(&mut self) {
        if let Some(held) = self.inbox.held.take() {
            self.dispatch(held.send);
        }
    }

    /// Count a held answer down; send it once due. True while one waits
    /// or has just gone, so its countdown redraws.
    pub(in crate::desk) fn tick_held(&mut self, tx: &mut Tx) -> bool {
        let Some(held) = &self.inbox.held else {
            return false;
        };
        let left = held.until - self.clock;
        if left <= 0.0 {
            self.send_held_answer();
        } else {
            tx.wake_after(Duration::from_secs_f64(left.min(STEP)));
        }
        true
    }

    /// Type `text` as the answer to `question` now. The runtime refuses a
    /// stale question, so a reply can't land on whatever the agent moved on to.
    pub(super) fn send_reply(&mut self, terminal: &ResourceId, question: &str, text: &str) {
        self.hand_back_asked_screen(terminal, question);
        let Some(client) = &self.connection.client else {
            return;
        };
        if self.answering(terminal) {
            return;
        }
        let draft = match self.picked_item() {
            Some(Item::Terminal(w))
                if &w.terminal == terminal && self.inbox.reply.text.trim() == text =>
            {
                w.ask
                    .filter(|ask| ask.id == question)
                    .map(|ask| (ask, self.inbox.reply.clone()))
            }
            _ => None,
        };
        let delivery = client.apply_answer(terminal, question, text);
        self.inbox.answers.insert(
            delivery,
            Answer {
                terminal: terminal.clone(),
                reply_epoch: self.inbox.reply_epoch,
                draft,
            },
        );
    }

    /// Send one decision now. Never retried: the event reports how it ended.
    pub(super) fn send_decision(&mut self, id: &str, decision: Decision) {
        #[cfg(feature = "line2")]
        if self.decide_on_two(id, decision) {
            return;
        }
        let Some(client) = &self.connection.client else {
            return;
        };
        let Some(id) = ApprovalId::parse(id) else {
            return;
        };
        if !client.with_control(|control| control.decide_approval(id, decision)) {
            self.say(NoticeKind::Error, "That decision is already on its way.");
        }
    }

    fn dispatch(&mut self, send: Send) {
        match send {
            Send::Reply {
                terminal,
                question,
                text,
            } => self.send_reply(&terminal, &question, &text),
            Send::Decide { id, decision } => self.send_decision(&id, decision),
            Send::Question {
                owner,
                response,
                from,
            } => self.send_question_answer(&owner, response, from),
        }
    }
}
