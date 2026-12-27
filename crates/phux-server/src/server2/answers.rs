//! Answers to what blocks ask.
//!
//! The creator of the block decides on an answer. This gives each one to it
//! once, however often its sender asks what became of it, and one at a time
//! for each question. What is remembered of an answer is which question it was
//! for and the verdict, here and in the server process that takes over. What it
//! says goes to the creator and nowhere else.
//!
//! A creator may take too long, or never say. Whoever waits then hears that
//! nobody knows. The answer stays with the creator, which may still take it,
//! so the question gets no other one until the creator says, changes or
//! closes the question, or goes.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use phux_core::actor::PrincipalKind;
use phux_core::block::{BlockKey, Caller, Evidence, RunId};
use phux_core::{OperationId, PrincipalId, Stamp};
use phux_protocol::v2::client::AskAnswer;
use phux_protocol::v2::server::Answered;
use phux_protocol::v2::{self as wire, Verdict};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{self, AnswerVerdict, AskId};
use tokio::sync::oneshot::Receiver;

use super::again::is_the_owner;
use super::client::Client;
use super::host::Server;
use super::same;
use crate::edge2::No;

/// How many verdicts are remembered.
const KEPT: usize = 512;

/// How long a creator gets to judge an answer. Its sender waits for that.
pub const JUDGES_WITHIN: Duration = Duration::from_secs(10);

/// A block, what it asks, and which revision of that.
type Question = (BlockKey, AskId, u64);

/// A client, and its number for the request.
type Waiter = (u32, u32);

/// See the [module](self).
#[derive(Debug)]
pub(super) struct Answers {
    /// How long a creator gets to judge one.
    within: Duration,
    /// Those that a creator has and did not judge yet.
    sent: BTreeMap<OperationId, Sent>,
    /// What became of the others, the newest last.
    judged: VecDeque<Judged>,
}

/// What became of an answer.
pub(super) type Judged = (OperationId, Question, AnswerVerdict);

#[derive(Debug)]
struct Sent {
    question: Question,
    /// The run that asked. The next one may ask the same again.
    run: Option<RunId>,
    waiting: Vec<Waiter>,
    /// The creator took too long. Whoever sent it was told so.
    is_late: bool,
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
    pub(super) const fn new(within: Duration) -> Self {
        Self {
            within,
            sent: BTreeMap::new(),
            judged: VecDeque::new(),
        }
    }

    /// What is known of this answer. If it is with its creator, `waiter` hears
    /// the verdict too.
    fn ask(&mut self, id: OperationId, question: &Question, waiter: Waiter) -> Known {
        if let Some(sent) = self.sent.get_mut(&id) {
            if sent.question != *question {
                return Known::Other;
            }
            if sent.is_late {
                return Known::Judged(AnswerVerdict::Unknown);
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

    /// Whether someone waits for a verdict.
    pub(super) fn is_waited_for(&self) -> bool {
        self.sent.values().any(|sent| !sent.waiting.is_empty())
    }

    /// All of them, for the next server process. It can't tell the verdict of
    /// one that its creator did not judge yet.
    pub(super) fn all(&self) -> impl Iterator<Item = Judged> + '_ {
        let sent = self.sent.iter();
        let sent = sent.map(|(id, sent)| (*id, sent.question.clone(), AnswerVerdict::Unknown));
        self.judged.iter().cloned().chain(sent)
    }

    pub(super) fn remember(&mut self, all: Vec<Judged>) {
        let older = all.len().saturating_sub(KEPT);
        self.judged.extend(all.into_iter().skip(older));
    }

    fn is_answered(&self, question: &Question, run: Option<RunId>) -> bool {
        let mut sent = self.sent.values();
        sent.any(|sent| sent.question == *question && sent.run == run)
    }

    /// The creator took too long for this one. Who waited for it.
    fn late(&mut self, id: OperationId) -> Vec<Waiter> {
        let Some(sent) = self.sent.get_mut(&id) else {
            return Vec::new();
        };
        sent.is_late = true;
        std::mem::take(&mut sent.waiting)
    }

    /// The creator said, or never will. Who still waited for it.
    fn judge(&mut self, id: OperationId, verdict: &AnswerVerdict) -> Vec<Waiter> {
        let Some(sent) = self.sent.remove(&id) else {
            return Vec::new();
        };
        if self.judged.len() >= KEPT {
            self.judged.pop_front();
        }
        // What its sender was told stays so.
        let told = if sent.is_late {
            AnswerVerdict::Unknown
        } else {
            verdict.clone()
        };
        self.judged.push_back((id, sent.question, told));
        sent.waiting
    }
}

/// Whether it is a person's device from when a pairing gave less.
fn is_an_old_phone(one: &Client) -> bool {
    one.kind == PrincipalKind::Human && one.rights.is_an_old_device()
}

/// Whether this is the person whom some questions are for, or why not.
fn as_person(one: &Client) -> Result<(), String> {
    if is_the_owner(one) {
        return Ok(());
    }
    let principal = &one.caller.actor.principal;
    Err(match principal {
        PrincipalId::Credential(id) if is_an_old_phone(one) => format!(
            "this device was paired before it could answer: run `phux workload repair-paired \
             {id}` on that computer, then connect again"
        ),
        _ if one.caller.evidence == Evidence::Unconfirmed => {
            "only the owner may answer it here, and phux can't tell which program this is from"
                .to_owned()
        }
        _ => "only the owner may answer it here; whoever may type can answer in the block itself"
            .to_owned(),
    })
}

/// Which question an answer is for.
fn asked(block: BlockKey, ask: &AskAnswer) -> Result<Question, No> {
    let unreadable = || No::new(ErrorCode::InvalidCommand, "malformed", "that is no answer");
    let asked = same::record(&ask.ask).ok_or_else(unreadable)?;
    Ok((block, asked, ask.revision))
}

impl Server {
    /// Someone answers what a block asks. The verdict follows.
    pub(super) fn answer(&mut self, client: u32, ask: &AskAnswer, now: Stamp) -> Result<(), No> {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let block = self.seen_block(one, ask.block)?.key;
        let by = (one.caller.clone(), as_person(one));
        if self.answered_before(client, block, ask)? {
            return Ok(());
        }
        // An answer is typed, or as good as that.
        if let Some(no) = self.held_from(block, client) {
            return Err(no);
        }
        let id = OperationId::from_bytes(*ask.operation.as_bytes());
        let question = asked(block, ask)?;
        let waiter = (client, ask.request_id);
        match self.give(id, &question, ask, by, now) {
            Err(verdict) => self.say_judged(waiter, id, verdict),
            Ok(verdict) => {
                let sent = Sent {
                    run: self.run_of(block),
                    question,
                    waiting: vec![waiter],
                    is_late: false,
                };
                self.answers.sent.insert(id, sent);
                self.await_verdict(id, verdict);
            }
        }
        Ok(())
    }

    /// Whether this was answered already. Its sender then hears the verdict.
    pub(super) fn answered_before(
        &mut self,
        client: u32,
        block: BlockKey,
        ask: &AskAnswer,
    ) -> Result<bool, No> {
        let id = OperationId::from_bytes(*ask.operation.as_bytes());
        let waiter = (client, ask.request_id);
        match self.answers.ask(id, &asked(block, ask)?, waiter) {
            Known::New => return Ok(false),
            Known::Sent => {}
            Known::Judged(verdict) => self.say_judged(waiter, id, verdict),
            Known::Other => {
                let why = "another answer had this id";
                return Err(No::new(ErrorCode::InvalidCommand, "id_used", why));
            }
        }
        Ok(true)
    }

    fn run_of(&self, block: BlockKey) -> Option<RunId> {
        let block = self.registry.model().block(block)?;
        Some(block.run.as_ref()?.id)
    }

    /// Give an answer to the block's creator, or say why it is not given.
    fn give(
        &mut self,
        id: OperationId,
        question: &Question,
        ask: &AskAnswer,
        (by, as_person): (Caller, Result<(), String>),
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
        if self.answers.is_answered(question, self.run_of(*block)) {
            return Err(refused("another answer to this is on its way"));
        }
        let answer = creator::Answer {
            ask: asked.clone(),
            revision: *revision,
            operation: id,
            by: by.attribution(),
            reply: same::record(&ask.reply.0).ok_or_else(|| refused("the answer can't be read"))?,
        };
        self.registry.answer(*block, answer, as_person, now)
    }

    fn await_verdict(&self, id: OperationId, mut verdict: Receiver<AnswerVerdict>) {
        let Some(host) = self.host() else {
            return;
        };
        let within = self.answers.within;
        tokio::task::spawn_local(async move {
            let said = if let Ok(said) = tokio::time::timeout(within, &mut verdict).await {
                said
            } else {
                host.with(|server, _| {
                    for waiter in server.answers.late(id) {
                        server.say_judged(waiter, id, AnswerVerdict::Unknown);
                    }
                });
                // Still taken when it comes: it was asked for.
                verdict.await
            };
            // Without one the creator went away with it.
            let verdict = said.unwrap_or(AnswerVerdict::Unknown);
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

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;
    use crate::policy::testing::{parse_scopes, scoped_grant};
    use crate::server2::rights::tests::guest::Place;
    use crate::workload::{LEGACY_PAIRED_DEVICE_SCOPE, PAIRED_DEVICE_WATCH_SCOPES};

    /// Its owner has it in their hands and can't know why else.
    #[tokio::test(start_paused = true)]
    async fn an_old_phone_hears_how_it_may_answer() -> Result<(), Box<dyn Error>> {
        let test = async {
            let place = Place::new().await?;
            let says = |scopes: &[&str], kind| -> Result<String, Box<dyn Error>> {
                let grant = scoped_grant(&parse_scopes(scopes), None)?;
                let one = place.join(&grant.with_kind(kind));
                let why = place.host.with(|server, _| {
                    let one = server.clients.get(&one.id);
                    one.map(|one| as_person(one).err().unwrap_or_default())
                });
                Ok(why.ok_or("it left")?)
            };
            let old = LEGACY_PAIRED_DEVICE_SCOPE;
            let [display, window] = PAIRED_DEVICE_WATCH_SCOPES;
            // A later server gave the same phone the other two.
            for scopes in [&[old][..], &[old, display, window]] {
                let why = says(scopes, PrincipalKind::Human)?;
                assert!(why.contains("phux workload repair-paired "), "{why}");
            }
            for (scopes, kind) in [
                (&["observe,input@global"][..], PrincipalKind::Human),
                (&[display, window], PrincipalKind::Human),
                (&[old, "observe@page"], PrincipalKind::Human),
                // The command would refuse it.
                (&[old], PrincipalKind::Automation),
            ] {
                let why = says(scopes, kind)?;
                assert!(why.starts_with("only the owner "), "{why}");
            }
            Ok(())
        };
        tokio::task::LocalSet::new().run_until(test).await
    }

    /// A creator that never says holds up its own question, and not the same
    /// one of a later run.
    #[test]
    fn the_next_run_may_ask_the_same() -> Result<(), Box<dyn Error>> {
        let question = (BlockKey::from_bytes([1; 16]), "word".parse()?, 1);
        let id = OperationId::from_bytes([2; 16]);
        let sent = Sent {
            question: question.clone(),
            run: Some(RunId(1)),
            waiting: vec![(1, 1)],
            is_late: false,
        };
        let mut answers = Answers::new(JUDGES_WITHIN);
        answers.sent.insert(id, sent);
        assert_eq!(answers.late(id), [(1, 1)]);
        assert!(answers.is_answered(&question, Some(RunId(1))));
        assert!(!answers.is_answered(&question, Some(RunId(2))));
        Ok(())
    }
}
