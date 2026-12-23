//! What happens on the line between a creator and the core under test.
//!
//! It watches both ways and says what the creator did wrong. It is also where
//! everything awkward is done to it: the line breaks after any message,
//! credit is held back, and commands arrive that were overtaken on their way.
//! So none of it is asked of the core.

mod fence;
mod watch;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use phux_core::block::{BlockKey, CreatorGeneration, RunId};
use phux_resource::creator::{Answer, AnswerVerdict, CallFailed, Declaration, Input, Stop};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::core::Use;
use crate::link::{Link, link};
use fence::Fences;
use watch::Watched;

/// Requests the tap makes itself start here, far from any core's.
const OWN: u32 = 1 << 31;

/// Where the line breaks around a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// After this many lines from the creator arrived.
    After(usize),
    /// When core asks for a start, before the creator hears of it.
    StartUndelivered,
    /// When the creator answers a start, before core hears of it.
    StartUnanswered,
    /// When the creator says how a run ended, before core hears of it.
    EndUnheard,
}

/// The line, over every connection of one creator.
#[derive(Debug, Clone, Default)]
pub struct Tap(Rc<RefCell<Tapped>>);

#[derive(Debug, Default)]
struct Tapped {
    /// Counts the connections.
    connection: u64,
    /// What was seen on the newest one.
    now: Watched,
    trouble: Option<Trouble>,
    /// How much credit the creator is told it has. Then it is the tap that
    /// gives it back.
    window: Option<u64>,
    holds: bool,
    /// Bytes to give back.
    owed: u64,
    faults: Vec<String>,
    unknown: Vec<String>,
    late: usize,
    /// Runs whose block is gone, once the creator said what became of them.
    over: BTreeSet<(BlockKey, RunId)>,
    settled: Vec<(BlockKey, String)>,
    /// The last start of each run, to repeat.
    starts: BTreeMap<(BlockKey, RunId), Value>,
    answers: BTreeMap<String, oneshot::Sender<Value>>,
    next: u32,
    /// Who said what on every connection, credit and fences left out.
    said: Vec<String>,
    fences: Fences,
    /// The newest connection carries nothing any more.
    is_over: bool,
    to_creator: Option<mpsc::Sender<String>>,
}

impl Tap {
    /// Tap a new connection. Takes the creator's end and gives core's.
    #[must_use]
    pub fn connect(&self, creator: Link) -> Link {
        let (ours, theirs) = link();
        {
            let mut tapped = self.0.borrow_mut();
            tapped.connection += 1;
            tapped.now = Watched::default();
            tapped.owed = 0;
            tapped.fences = Fences::default();
            tapped.is_over = false;
            tapped.to_creator = Some(creator.send.clone());
        }
        let connection = self.0.borrow().connection;
        let tap = self.clone();
        // One task, so that a break is a break both ways.
        tokio::task::spawn_local(async move {
            tap.carry(connection, ours, creator).await;
            let mut tapped = tap.0.borrow_mut();
            if tapped.connection == connection {
                tapped.is_over = true;
            }
        });
        theirs
    }

    /// Carry lines both ways until the connection is over.
    async fn carry(&self, connection: u64, core: Link, creator: Link) {
        let Link {
            send: to_core,
            recv: mut from_core,
        } = core;
        let Link {
            send: to_creator,
            recv: mut from_creator,
        } = creator;
        loop {
            let (line, core_said, to) = tokio::select! {
                biased;
                line = from_creator.recv() => (line, false, &to_core),
                line = from_core.recv() => (line, true, &to_creator),
            };
            let Some(line) = line else { return };
            // What is left on an older connection is still carried, and says
            // nothing about this one.
            if self.0.borrow().connection != connection {
                if to.send(line).await.is_err() {
                    return;
                }
                continue;
            }
            let passed = self.0.borrow_mut().pass(line, core_said);
            match passed {
                Passed::On(line) => {
                    if to.send(line).await.is_err() {
                        return;
                    }
                }
                Passed::Kept => {}
                Passed::Broken => return,
            }
            if self.0.borrow_mut().breaks_after(core_said) {
                return;
            }
            self.give_back(&to_creator);
        }
    }

    /// Break the line at the next chance.
    pub fn trouble(&self, how: Trouble) {
        self.0.borrow_mut().trouble = Some(how);
    }

    /// Tell creators that connect from now on that they have this much
    /// credit, and once they have listed what they have, give none back.
    pub fn hold_credit(&self, window: u64) {
        let mut tapped = self.0.borrow_mut();
        tapped.window = Some(window);
        tapped.holds = true;
    }

    /// Give back what was held, and go on giving it back.
    pub fn give_credit(&self) {
        self.0.borrow_mut().holds = false;
        let to_creator = self.0.borrow().to_creator.clone();
        if let Some(to_creator) = to_creator {
            self.give_back(&to_creator);
        }
    }

    fn give_back(&self, to_creator: &mpsc::Sender<String>) {
        let bytes = self.0.borrow_mut().credit_due();
        if let Some(bytes) = bytes {
            let credit = json!({"type": "credit", "bytes": bytes});
            drop(to_creator.try_send(credit.to_string()));
        }
    }

    /// Say something to the creator that core did not say.
    pub fn say(&self, line: &Value) {
        let tapped = self.0.borrow();
        if let Some(to_creator) = &tapped.to_creator {
            drop(to_creator.try_send(line.to_string()));
        }
    }

    /// Everything the creator said that it may not say.
    #[must_use]
    pub fn faults(&self) -> Vec<String> {
        self.0.borrow().faults.clone()
    }

    /// The messages it said it does not know.
    #[must_use]
    pub fn unknown(&self) -> Vec<String> {
        self.0.borrow().unknown.clone()
    }

    /// How often it went on about a run whose block is gone after it had said
    /// what became of it. What it said before that may have been on its way
    /// when the block was closed.
    #[must_use]
    pub fn late(&self) -> usize {
        self.0.borrow().late
    }

    /// How many messages went through, and which since `from` of them did.
    #[must_use]
    pub fn said(&self, from: usize) -> (usize, String) {
        let said = &self.0.borrow().said;
        let since = said.get(from..).unwrap_or_default();
        (said.len(), since.join(", "))
    }

    /// Runs whose block is gone that it answered for, and with what.
    #[must_use]
    pub fn settled(&self) -> Vec<(BlockKey, String)> {
        self.0.borrow().settled.clone()
    }

    /// Its registration on this connection.
    #[must_use]
    pub fn generation(&self) -> Option<CreatorGeneration> {
        self.0.borrow().now.generation
    }

    /// Whether it gave its whole list on this connection.
    #[must_use]
    pub fn listed(&self) -> bool {
        self.0.borrow().now.listed
    }

    /// What it declared on this connection, as this build reads it.
    #[must_use]
    pub fn declaration(&self) -> Option<Declaration> {
        let tapped = self.0.borrow();
        let read = Declaration::read(tapped.now.declaration.as_ref()?);
        read.ok().map(|read| read.declaration)
    }

    /// Ask for a run again that core asked for once.
    ///
    /// # Errors
    ///
    /// It did not say that it runs.
    pub async fn start_again(&self, block: BlockKey, run: RunId) -> Result<(), String> {
        let start = self.0.borrow().starts.get(&(block, run)).cloned();
        let mut start = start.ok_or("core never started it")?;
        start["generation"] = json!(self.generation());
        let answer = self.wait(format!("start {block} {run}"), &start).await?;
        if answer["type"] == "block_started" {
            return Ok(());
        }
        Err(format!("it said {answer}"))
    }

    /// Use a method of a run in core's place.
    ///
    /// # Errors
    ///
    /// Why there is no result.
    pub async fn call(
        &self,
        (block, run): (BlockKey, RunId),
        used: Use,
        operation: String,
    ) -> Result<(), CallFailed> {
        let request = {
            let mut tapped = self.0.borrow_mut();
            tapped.next += 1;
            OWN + tapped.next
        };
        let unknown = |why: String| CallFailed::Unknown { why };
        let from = serde_json::to_value(&used.from).unwrap_or_default();
        let args = phux_resource::creator::OpaqueText(used.args);
        let args = serde_json::to_value(args).unwrap_or_default();
        let call = json!({
            "type": "block_call", "request": request,
            "of": {"block": block, "run": run, "generation": self.generation()},
            "call": {
                "method": used.method, "args": args, "from": from,
                "operation": operation, "within_ms": 1000,
            },
        });
        let answer = self.wait(format!("request {request}"), &call).await;
        let answer = answer.map_err(unknown)?["answer"].clone();
        match serde_json::from_value(answer["failed"].clone()) {
            Ok(failed) => Err(failed),
            Err(_) if answer["ok"].is_object() => Ok(()),
            Err(error) => Err(unknown(error.to_string())),
        }
    }

    /// Send an answer without looking at the question, as a core that lost a
    /// race would.
    pub async fn answer(&self, (block, run): (BlockKey, RunId), answer: &Answer) -> AnswerVerdict {
        let operation = answer.operation;
        let message = json!({
            "type": "block_answer", "block": block, "run": run,
            "generation": self.generation(), "answer": answer,
        });
        let said = self.wait(format!("answer {operation}"), &message).await;
        let verdict = said.map(|said| serde_json::from_value(said["verdict"].clone()));
        verdict
            .ok()
            .and_then(Result::ok)
            .unwrap_or(AnswerVerdict::Unknown)
    }

    async fn wait(&self, what: String, message: &Value) -> Result<Value, String> {
        let (send, recv) = oneshot::channel();
        self.0.borrow_mut().answers.insert(what.clone(), send);
        self.say(message);
        let said = tokio::time::timeout(crate::PATIENCE, recv).await;
        match said {
            Ok(Ok(said)) => Ok(said),
            _ => Err(format!("never answered: {what}")),
        }
    }

    /// Two commands that were overtaken on their way: one for another
    /// registration, and one for another run.
    pub fn say_overtaken(&self, (block, run): (BlockKey, RunId), command: &Overtaken) {
        let generation = self.generation().unwrap_or_default();
        for (run, generation) in [(run.0, generation.0 + 1000), (run.0 + 1000, generation.0)] {
            let mut message = match command {
                Overtaken::Stop(how) => json!({"type": "block_stop", "how": how}),
                Overtaken::Input(input) => json!({"type": "block_input", "input": input}),
            };
            message["block"] = json!(block);
            message["run"] = json!(run);
            message["generation"] = json!(generation);
            self.say(&message);
        }
    }
}

/// A command that comes too late.
#[derive(Debug, Clone)]
pub enum Overtaken {
    /// Stop.
    Stop(Stop),
    /// Input.
    Input(Input),
}

/// What becomes of a line.
enum Passed {
    /// It goes on, maybe changed.
    On(String),
    /// It was the tap's own.
    Kept,
    /// The line is broken.
    Broken,
}
