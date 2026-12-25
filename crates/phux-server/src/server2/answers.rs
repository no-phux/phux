//! Answers to what blocks ask.
//!
//! The creator of the block decides on an answer. This gives each one to it
//! once, however often its sender asks what became of it, and one at a time
//! for each question. What is remembered of an answer is which question it was
//! for and the verdict, only here and only while the server runs. What it says
//! goes to the creator and nowhere else.

use std::collections::{BTreeMap, VecDeque};

use phux_core::block::BlockKey;
use phux_core::{OperationId, Stamp};
use phux_protocol::kinds::Verb;
use phux_protocol::v2::client::AskAnswer;
use phux_protocol::v2::server::Answered;
use phux_protocol::v2::{self as wire, Verdict};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{self, AnswerVerdict, AskId};
use tokio::sync::oneshot::Receiver;

use super::host::{Server, owner};
use super::same;
use crate::edge2::No;

/// How many verdicts are remembered.
const KEPT: usize = 512;

/// A block, what it asks, and which revision of that.
type Question = (BlockKey, AskId, u64);

/// A client, and its number for the request.
type Waiter = (u32, u32);

/// See the [module](self).
#[derive(Debug, Default)]
pub(super) struct Answers {
    /// Those that a creator has and did not judge yet.
    sent: BTreeMap<OperationId, Sent>,
    /// What became of the others, the newest last.
    judged: VecDeque<(OperationId, Question, AnswerVerdict)>,
}

#[derive(Debug)]
struct Sent {
    question: Question,
    waiting: Vec<Waiter>,
}

/// What is known of an answer by its id.
enum Known {
    New,
    /// Its creator has it.
    Sent,
    Judged(AnswerVerdict),
    /// The id is of an answer to something else.
    Other,
}

impl Answers {
    /// What is known of this answer. If it is with its creator, `waiter` hears
    /// the verdict too.
    fn ask(&mut self, id: OperationId, question: &Question, waiter: Waiter) -> Known {
        if let Some(sent) = self.sent.get_mut(&id) {
            if sent.question != *question {
                return Known::Other;
            }
            sent.waiting.push(waiter);
            return Known::Sent;
        }
        match self.judged.iter().find(|(judged, ..)| *judged == id) {
            None => Known::New,
            Some((_, of, verdict)) if of == question => Known::Judged(verdict.clone()),
            Some(_) => Known::Other,
        }
    }

    fn is_answered(&self, question: &Question) -> bool {
        self.sent.values().any(|sent| sent.question == *question)
    }

    fn judge(&mut self, id: OperationId, verdict: &AnswerVerdict) -> Vec<Waiter> {
        let Some(sent) = self.sent.remove(&id) else {
            return Vec::new();
        };
        if self.judged.len() >= KEPT {
            self.judged.pop_front();
        }
        self.judged.push_back((id, sent.question, verdict.clone()));
        sent.waiting
    }
}

impl Server {
    /// Someone answers what a block asks. The verdict follows.
    pub(super) fn answer(&mut self, client: u32, ask: &AskAnswer, now: Stamp) -> Result<(), No> {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let block = self.seen_block(one, ask.block)?.key;
        if !one.may.contains(Verb::Input) {
            let why = "you may not answer it";
            return Err(No::new(ErrorCode::PermissionDenied, "not_allowed", why));
        }
        let id = OperationId::from_bytes(*ask.operation.as_bytes());
        let unreadable = || No::new(ErrorCode::InvalidCommand, "malformed", "that is no answer");
        let asked: AskId = same::record(&ask.ask).ok_or_else(unreadable)?;
        let question = (block, asked, ask.revision);
        let waiter = (client, ask.request_id);
        match self.answers.ask(id, &question, waiter) {
            Known::New => {}
            Known::Sent => return Ok(()),
            Known::Judged(verdict) => {
                self.say_judged(waiter, id, verdict);
                return Ok(());
            }
            Known::Other => {
                let why = "another answer had this id";
                return Err(No::new(ErrorCode::InvalidCommand, "id_used", why));
            }
        }
        match self.give(id, &question, ask, now) {
            Err(verdict) => self.say_judged(waiter, id, verdict),
            Ok(verdict) => {
                let waiting = vec![waiter];
                self.answers.sent.insert(id, Sent { question, waiting });
                self.await_verdict(id, verdict);
            }
        }
        Ok(())
    }

    /// Give an answer to the block's creator, or say why it is not given.
    fn give(
        &mut self,
        id: OperationId,
        question: &Question,
        ask: &AskAnswer,
        now: Stamp,
    ) -> Result<Receiver<AnswerVerdict>, AnswerVerdict> {
        let (block, asked, revision) = question;
        let refused = |why: &str| AnswerVerdict::Refused { why: why.into() };
        let open = self.registry.asks(*block);
        let open = open.iter().find(|open| open.id == *asked);
        let open = open.filter(|open| open.revision == *revision);
        if open.is_none_or(|open| open.until.is_some_and(|until| now > until)) {
            return Err(AnswerVerdict::TooLate);
        }
        if self.answers.is_answered(question) {
            return Err(refused("another answer to this is on its way"));
        }
        let answer = creator::Answer {
            ask: asked.clone(),
            revision: *revision,
            operation: id,
            by: owner().attribution(),
            reply: same::record(&ask.reply.0).ok_or_else(|| refused("the answer can't be read"))?,
        };
        self.registry.answer(*block, answer, now)
    }

    fn await_verdict(&self, id: OperationId, verdict: Receiver<AnswerVerdict>) {
        let Some(host) = self.host() else {
            return;
        };
        tokio::task::spawn_local(async move {
            // The creator went away with it.
            let verdict = verdict.await.unwrap_or(AnswerVerdict::Unknown);
            host.with(|server, _| {
                for waiter in server.answers.judge(id, &verdict) {
                    server.say_judged(waiter, id, verdict.clone());
                }
            });
        });
    }

    fn say_judged(&self, (client, request_id): Waiter, id: OperationId, verdict: AnswerVerdict) {
        let (verdict, why) = match verdict {
            AnswerVerdict::Taken => (Verdict::Taken, None),
            AnswerVerdict::Refused { why } => (Verdict::Refused, Some(why)),
            AnswerVerdict::TooLate => (Verdict::TooLate, None),
            AnswerVerdict::Unknown => (Verdict::Unknown, None),
        };
        let answered = Answered {
            request_id,
            verdict,
            why,
            operation: Some(wire::OperationId::from_bytes(*id.as_bytes())),
        };
        self.say(client, answered);
    }
}
