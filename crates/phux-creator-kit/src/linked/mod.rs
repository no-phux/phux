//! Serves a linked creator over a link, so it can be checked like any other.
//!
//! It does what the server does for one: hands out the ports, takes the fast
//! way in when there is one, and carries runs from one server process to the
//! next.

mod core;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use phux_core::block::{BlockKey, CreatorGeneration, ExternalId, FlavorName, RunId};
use phux_resource::creator::{
    Announced, Answered, Asked, BlockIo, BlockPort, CallFailed, CoreSide, Creator, CreatorPort,
    Cut, Encoded, FastPort, Flavor, FromCreator, Gone, Inline, Input, InputEncoder, InputVerdict,
    Local, NotQueued, OpaqueText, Ready, Receipt, Refused, Report, Resume, RunAt, Secret, Start,
    StartFailed, Started, Stop, ToCore, ToCreator, ViewFailed, ViewStart,
};
use tokio::sync::{Notify, mpsc};

use crate::link::{Link, link};
use core::Core;

/// A linked creator, and the runs it holds.
#[derive(Debug, Clone)]
pub struct Linked {
    creator: Arc<dyn Creator>,
    runs: Runs,
    carried: Rc<RefCell<BTreeMap<(BlockKey, RunId), Resume>>>,
    /// The runs that are being taken back, each with the stop that came
    /// meanwhile.
    resuming: Rc<RefCell<Resuming>>,
    proof: Rc<RefCell<Option<Secret>>>,
}

type Runs = Rc<RefCell<BTreeMap<(BlockKey, RunId), Held>>>;
type Resuming = BTreeMap<(BlockKey, RunId), Option<Stop>>;

/// Bytes that may still be sent.
#[derive(Debug, Default)]
struct Purse {
    left: Cell<u64>,
    filled: Notify,
}

impl Purse {
    fn fill(&self, bytes: u64) {
        self.left.set(self.left.get().saturating_add(bytes));
        self.filled.notify_waiters();
    }

    async fn pay(&self, bytes: u64) {
        loop {
            let filled = self.filled.notified();
            if let Some(left) = self.left.get().checked_sub(bytes) {
                self.left.set(left);
                return;
            }
            filled.await;
        }
    }
}

/// One run, as the server holds it.
#[derive(Debug)]
struct Held {
    /// The registration it was given to. A command that names another was
    /// overtaken on its way and is not for this one.
    generation: CreatorGeneration,
    io: Arc<dyn BlockIo>,
    fast: Option<FastPort>,
    encoder: Option<Box<dyn InputEncoder>>,
    start: Option<Start>,
}

impl Linked {
    /// A stop for a run that isn't here yet. One for a run that is over is
    /// nobody's.
    fn stop_later(&self, key: (BlockKey, RunId), how: Stop) {
        let mut resuming = self.resuming.borrow_mut();
        if self.carried.borrow().contains_key(&key) || resuming.contains_key(&key) {
            resuming.insert(key, Some(how));
        }
    }

    /// Hold `creator` as a server would.
    #[must_use]
    pub fn new(creator: Arc<dyn Creator>) -> Self {
        Self {
            creator,
            runs: Runs::default(),
            carried: Rc::default(),
            resuming: Rc::default(),
            proof: Rc::default(),
        }
    }

    /// Ask every run for what must survive, as a server does before it
    /// replaces itself, and let go of the runs. The first time the next process
    /// never comes, so each is given back, and is asked again.
    pub async fn hand_over(&self) {
        let runs = std::mem::take(&mut *self.runs.borrow_mut());
        for (key, held) in runs {
            drop(held.io.carry().await);
            let carried = held.io.carry().await;
            if let (Ok(Some(mut carried)), Some(start)) = (carried, held.start) {
                std::mem::take(&mut carried.hold).taken();
                let resume = Resume { start, carried };
                self.carried.borrow_mut().insert(key, resume);
            }
        }
    }

    /// Serve the creator on a new link and return core's end.
    #[must_use]
    pub fn connect(&self) -> Link {
        let (ours, theirs) = link();
        let Link { send, mut recv } = ours;
        let (say, mut said) = mpsc::unbounded_channel::<ToCore>();
        let credit = Rc::new(Purse::default());
        let purse = credit.clone();
        tokio::task::spawn_local(async move {
            let mut first = true;
            while let Some(message) = said.recv().await {
                // A message too large for a line is dropped, and the check
                // that waits for it says so.
                let Ok(line) = message.to_line() else {
                    continue;
                };
                if !std::mem::take(&mut first) {
                    purse.pay(line.len() as u64).await;
                }
                if send.send(line).await.is_err() {
                    return;
                }
            }
        });
        let declaration = self.creator.declare();
        let serve = Rc::new(Serve {
            linked: self.clone(),
            credit,
            flavors: declaration.flavors.iter().cloned().map(Arc::new).collect(),
            core: Arc::new(Core {
                say,
                announcing: Mutex::default(),
            }),
        });
        let register = FromCreator::CreatorRegister {
            declaration: serde_json::to_value(&declaration).unwrap_or_default(),
            proof: self.proof.borrow().clone(),
        };
        serve.core.said(register);
        tokio::task::spawn_local(async move {
            while let Some(line) = recv.recv().await {
                if let Ok(line) = ToCreator::from_line(&line) {
                    serve.take(line.message);
                } else {
                    serve.core.unsupported(&line);
                }
            }
        });
        theirs
    }
}

/// One registration of a linked creator.
struct Serve {
    linked: Linked,
    credit: Rc<Purse>,
    flavors: Arc<[Arc<Flavor>]>,
    core: Arc<Core>,
}

impl Serve {
    fn port(&self, at: RunAt, flavor: &FlavorName) -> Option<BlockPort> {
        let mut flavors = self.flavors.iter();
        let flavor = flavors.find(|known| known.name == *flavor)?.clone();
        Some(BlockPort::new(at, flavor, self.core.clone()))
    }

    fn held<R>(&self, at: RunAt, f: impl FnOnce(&mut Held) -> R) -> Option<R> {
        let mut runs = self.linked.runs.borrow_mut();
        let held = runs.get_mut(&(at.block, at.run));
        held.filter(|held| held.generation == at.generation).map(f)
    }

    fn io(&self, at: RunAt) -> Option<Arc<dyn BlockIo>> {
        self.held(at, |held| held.io.clone())
    }

    /// Answer when `work` is done.
    fn later<T: 'static>(&self, work: Local<T>, say: impl FnOnce(T) -> FromCreator + 'static) {
        let core = self.core.clone();
        tokio::task::spawn_local(async move {
            let result = work.await;
            core.said(say(result));
        });
    }

    fn call(&self, asked: Asked) {
        let request = asked.request;
        let work = match asked.of {
            None => self.linked.creator.call(asked.call),
            Some(at) => match self.io(at) {
                Some(io) => io.call(asked.call),
                None => over(CallFailed::Refused {
                    why: "that run is over".to_owned(),
                }),
            },
        };
        self.later(work, move |result| FromCreator::BlockResult {
            request,
            answer: result.map(OpaqueText).into(),
        });
    }

    fn take(self: &Rc<Self>, message: ToCreator) {
        match message {
            ToCreator::CreatorReady(ready) => {
                let this = self.clone();
                tokio::task::spawn_local(async move { this.ready(&ready).await });
            }
            ToCreator::BlockStart { generation, start } => self.start(generation, *start),
            ToCreator::ReviewStart {
                request,
                flavor,
                saved,
                kept,
            } => {
                let answer = self
                    .linked
                    .creator
                    .review(&flavor, &saved, kept.as_ref())
                    .into();
                self.core.said(FromCreator::StartReview { request, answer });
            }
            ToCreator::BlockAnnounced { external, answer } => {
                self.announced(&external, answer.into());
            }
            ToCreator::BlockInput { at, input } => self.input(at, input),
            ToCreator::BlockResize { at, size } => {
                // The server tells whoever set the size; nobody waits here.
                if let Some(Err(refused)) = self.io(at).map(|io| io.resize(size)) {
                    drop(refused);
                }
            }
            ToCreator::BlockWatched {
                at,
                output,
                watched,
            } => {
                if let Some(io) = self.io(at) {
                    io.watched(&output, watched);
                }
            }
            ToCreator::BlockRead(asked) | ToCreator::BlockCall(asked) => self.call(asked),
            ToCreator::BlockView { request, at, view } => {
                let work = self.io(at).map_or_else(
                    || {
                        over(ViewFailed::Refused {
                            why: "that run is over".to_owned(),
                        })
                    },
                    |io| io.view(view),
                );
                self.later(work, move |view| FromCreator::BlockCut {
                    request,
                    answer: shared(view).into(),
                });
            }
            ToCreator::BlockAnswer { at, answer } => {
                let (ask, operation) = (answer.ask.clone(), answer.operation);
                let work = self.io(at).map_or_else(
                    || -> Local<_> {
                        Box::pin(std::future::ready(
                            phux_resource::creator::AnswerVerdict::TooLate,
                        ))
                    },
                    |io| io.answer(*answer),
                );
                self.later(work, move |verdict| FromCreator::AnswerTaken {
                    at,
                    ask,
                    operation,
                    verdict,
                });
            }
            ToCreator::BlockSave { request, at } => {
                let work = self
                    .io(at)
                    .map_or_else(|| over(Refused::new("that run is over")), |io| io.save());
                self.later(work, move |saved| FromCreator::BlockSaved {
                    request,
                    answer: Answered::from(saved.map(|saved| saved.map(OpaqueText))),
                });
            }
            ToCreator::BlockStop { at, how } => {
                if let Some(io) = self.io(at) {
                    io.stop(how);
                } else {
                    self.linked.stop_later((at.block, at.run), how);
                }
            }
            ToCreator::BlockClosed { at, gone } => {
                let this = self.clone();
                tokio::task::spawn_local(async move { this.closed(at, gone).await });
            }
            ToCreator::Credit { bytes } => self.credit.fill(bytes),
            // A linked creator has one registration at a time, so nobody else
            // can hold what is its own. What `run_answered` closes comes
            // with a `block_closed`.
            ToCreator::CreatorRefused { .. }
            | ToCreator::CreatorReplaced
            | ToCreator::RunAnswered { .. }
            | ToCreator::BlockReleased { .. }
            | ToCreator::Refused { .. }
            | ToCreator::Unsupported { .. } => {}
        }
    }

    /// Take back what was carried here, and only then say the creator is
    /// registered: it says when its own list is done.
    async fn ready(&self, ready: &Ready) {
        let generation = ready.generation;
        self.linked.proof.replace(Some(ready.proof.clone()));
        self.credit.fill(ready.limits.credit);
        for run in &ready.runs {
            let key = (run.block.block, run.run);
            let Some(resume) = self.linked.carried.borrow_mut().remove(&key) else {
                continue;
            };
            let at = RunAt {
                block: key.0,
                run: key.1,
                generation,
            };
            // The run is the creator's before it is asked, so what it says
            // meanwhile is heard.
            let proc = None;
            self.core.said(FromCreator::RunResumed { at, proc });
            if !self.resume(at, resume).await {
                self.core.report(at, Report::BlockLost);
            }
        }
        let port = CreatorPort::new(generation, self.flavors.clone(), self.core.clone());
        self.linked.creator.registered(port);
    }

    /// End a run whose block is gone. One that was carried here is taken back
    /// first: it still runs, and only its creator can end it.
    async fn closed(&self, at: RunAt, gone: Gone) {
        let key = (at.block, at.run);
        let carried = self.linked.carried.borrow_mut().remove(&key);
        if let Some(resume) = carried {
            self.resume(at, resume).await;
        }
        let io = self.io(at);
        self.linked.runs.borrow_mut().remove(&key);
        match io {
            Some(io) => io.closed(gone),
            None => self.core.report(at, Report::BlockLost),
        }
    }

    async fn resume(&self, at: RunAt, resume: Resume) -> bool {
        let key = (at.block, at.run);
        self.linked.resuming.borrow_mut().entry(key).or_default();
        let is_back = self.take_back(at, resume).await;
        let stop = self.linked.resuming.borrow_mut().remove(&key).flatten();
        if let (Some(how), Some(io)) = (stop, self.io(at)) {
            io.stop(how);
        }
        is_back
    }

    async fn take_back(&self, at: RunAt, resume: Resume) -> bool {
        let start = resume.start.clone();
        let Some(port) = self.port(at, &start.flavor) else {
            return false;
        };
        let resumed = self.linked.creator.resume(resume, port).await;
        let Ok(started) = resumed else {
            return false;
        };
        let proc = started.proc;
        hold(&self.linked.runs, at, started, Some(start));
        if proc.is_some() {
            self.core.said(FromCreator::RunResumed { at, proc });
        }
        true
    }

    fn start(&self, generation: CreatorGeneration, start: Start) {
        let at = RunAt {
            block: start.block.block,
            run: start.run,
            generation,
        };
        let Some(port) = self.port(at, &start.flavor) else {
            let failed = StartFailed {
                stage: "flavor".to_owned(),
                errno: None,
                why: "no such flavor".to_owned(),
            };
            return self.core.said(FromCreator::BlockFailed { at, failed });
        };
        let work = self.linked.creator.start(start.clone(), port);
        let runs = self.linked.runs.clone();
        self.later(work, move |result| match result {
            Ok(started) => {
                let proc = started.proc;
                hold(&runs, at, started, Some(start));
                FromCreator::BlockStarted { at, proc }
            }
            Err(failed) => FromCreator::BlockFailed { at, failed },
        });
    }

    /// Tell whoever announced something, and keep the way to reach it.
    fn announced(&self, external: &ExternalId, answer: Result<Announced, Refused>) {
        let Some(waiting) = self.core.waiting().remove(external) else {
            return;
        };
        if let Some((block, run)) = answer.as_ref().ok().and_then(Announced::owned) {
            let at = RunAt {
                block,
                run,
                generation: waiting.generation,
            };
            let started = Started {
                io: waiting.io,
                fast: None,
                proc: None,
            };
            hold(&self.linked.runs, at, started, None);
        }
        drop(waiting.answer.send(answer));
    }

    fn input(&self, at: RunAt, input: Input) {
        let operation = input.operation;
        let core = self.core.clone();
        let judge = move |verdict| {
            if let Some(operation) = operation {
                core.judged(at, operation, verdict);
            }
        };
        let verdict = self.held(at, |held| match held.fast.clone() {
            Some(fast) => fast_input(held, &fast, &input, judge.clone()),
            None => held.io.input(input),
        });
        match verdict {
            Some(Some(verdict)) => judge(verdict),
            // It says so itself.
            Some(None) => {}
            None => judge(InputVerdict::NotTaken),
        }
    }
}

/// Keep a run once it started.
fn hold(runs: &Runs, at: RunAt, started: Started, start: Option<Start>) {
    let held = Held {
        generation: at.generation,
        io: started.io,
        fast: started.fast,
        encoder: None,
        start,
    };
    runs.borrow_mut().insert((at.block, at.run), held);
}

/// Deliver input the way the server's own lanes do: inline when nothing is
/// ahead of it, else queued behind what is.
fn fast_input(
    held: &mut Held,
    fast: &FastPort,
    input: &Input,
    judge: impl FnOnce(InputVerdict) + Send + 'static,
) -> Option<InputVerdict> {
    let (_, inline) = fast.try_inline(input);
    match inline {
        Inline::Wrote => return Some(InputVerdict::Taken),
        Inline::Handled(verdict) => return Some(verdict),
        Inline::Busy => {}
    }
    let ahead = fast.arm_lane();
    let encoder = match &mut held.encoder {
        Some(encoder) if !encoder.is_closed() => encoder,
        slot => match fast.encoder() {
            Ok(encoder) => slot.insert(encoder),
            Err(error) => return Some(refused(&error)),
        },
    };
    let prepared = match encoder.prepare(input) {
        Ok(Some(prepared)) => prepared,
        Ok(None) => return Some(InputVerdict::Taken),
        Err(error) => return Some(refused(&error)),
    };
    let Some(credit) = fast.credits().try_take() else {
        return Some(InputVerdict::NotTaken);
    };
    let mut request = Encoded::from(prepared);
    request.credit = Some(credit);
    request.ahead = ahead;
    request.receipt = Some(Receipt::new(judge));
    match fast.submit(request) {
        Ok(()) => {}
        Err(NotQueued::Full(mut request) | NotQueued::Closed(mut request)) => {
            if let Some(receipt) = request.receipt.take() {
                receipt.say(InputVerdict::NotTaken);
            }
        }
    }
    None
}

fn refused(error: &phux_resource::creator::InputError) -> InputVerdict {
    InputVerdict::Refused {
        why: error.to_string(),
    }
}

fn over<T: 'static, E: 'static>(error: E) -> Local<Result<T, E>> {
    Box::pin(std::future::ready(Err(error)))
}

/// A viewer over a link can only be served the shared way.
fn shared(view: Result<ViewStart, ViewFailed>) -> Result<Cut, ViewFailed> {
    match view? {
        ViewStart::Shared { cut, .. } => Ok(cut),
        ViewStart::Own(_) => Err(ViewFailed::NoFormat),
    }
}
