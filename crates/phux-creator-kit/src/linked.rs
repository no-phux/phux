//! Serves a linked creator over a link, so it can be checked like any other.
//!
//! It does what the server does for one: hands out the ports, takes the fast
//! way in when there is one, and carries runs from one server process to the
//! next.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use phux_core::OperationId;
use phux_core::block::{BlockKey, BlockRef, CreatorGeneration, ExternalId, FlavorName, RunId};
use phux_resource::creator::{
    Announce, Announced, Answered, BlockIo, BlockPort, Body, CallFailed, CoreSide, Creator,
    CreatorPort, Cut, CutWhy, Encoded, FastPort, Flavor, FromCreator, Inline, Input, InputEncoder,
    InputVerdict, Item, Local, NotQueued, OpaqueText, Ready, Receipt, Refused, Report, Reported,
    Resume, RunAt, Start, StartFailed, Started, StreamSide, Tag, ToCore, ToCreator, ViewFailed,
    ViewStart, Withdrawn,
};
use tokio::sync::{mpsc, oneshot};

use crate::link::{Link, link};

/// A linked creator, and the runs it holds.
#[derive(Debug, Clone)]
pub struct Linked {
    creator: Arc<dyn Creator>,
    runs: Runs,
    carried: Rc<RefCell<BTreeMap<(BlockKey, RunId), Resume>>>,
}

type Runs = Rc<RefCell<BTreeMap<(BlockKey, RunId), Held>>>;

/// One run, as the server holds it.
#[derive(Debug)]
struct Held {
    io: Arc<dyn BlockIo>,
    fast: Option<FastPort>,
    encoder: Option<Box<dyn InputEncoder>>,
    start: Option<Start>,
}

impl Linked {
    /// Hold `creator` as a server would.
    #[must_use]
    pub fn new(creator: Arc<dyn Creator>) -> Self {
        Self {
            creator,
            runs: Runs::default(),
            carried: Rc::default(),
        }
    }

    /// Ask every run for what must survive, as a server does before it
    /// replaces itself, and let go of the runs.
    pub async fn hand_over(&self) {
        let runs = std::mem::take(&mut *self.runs.borrow_mut());
        for (key, held) in runs {
            let carried = held.io.carry().await;
            if let (Ok(Some(carried)), Some(start)) = (carried, held.start) {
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
        tokio::task::spawn_local(async move {
            while let Some(message) = said.recv().await {
                // A message too large for a line is dropped, and the check
                // that waits for it says so.
                let Ok(line) = message.to_line() else {
                    continue;
                };
                if send.send(line).await.is_err() {
                    return;
                }
            }
        });
        let declaration = self.creator.declare();
        let serve = Rc::new(Serve {
            linked: self.clone(),
            flavors: declaration.flavors.iter().cloned().map(Arc::new).collect(),
            core: Arc::new(Core {
                say,
                announcing: Mutex::default(),
            }),
        });
        let register = FromCreator::CreatorRegister {
            declaration: serde_json::to_value(&declaration).unwrap_or_default(),
            last: None,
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
        runs.get_mut(&(at.block, at.run)).map(f)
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
            } => {
                let answer = self.linked.creator.review(&flavor, &saved).into();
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
            ToCreator::BlockRead(asked) | ToCreator::BlockCall(asked) => {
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
                }
            }
            ToCreator::BlockClosed { at } => {
                let held = self.linked.runs.borrow_mut().remove(&(at.block, at.run));
                if let Some(held) = held {
                    held.io.closed();
                }
            }
            ToCreator::CreatorRefused { .. }
            | ToCreator::Credit { .. }
            | ToCreator::Refused { .. }
            | ToCreator::Unsupported { .. } => {}
        }
    }

    /// Take back what was carried here, and only then say the creator is
    /// registered: it says when its own list is done.
    async fn ready(&self, ready: &Ready) {
        let generation = ready.generation;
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
            let start = resume.start.clone();
            if let Some(port) = self.port(at, &run.flavor) {
                // The run is the creator's before it is asked, so what it
                // says meanwhile is heard.
                let proc = None;
                self.core.said(FromCreator::RunResumed { at, proc });
                match self.linked.creator.resume(resume, port).await {
                    Ok(started) => {
                        let proc = started.proc;
                        hold(&self.linked.runs, at, started, Some(start));
                        self.core.said(FromCreator::RunResumed { at, proc });
                    }
                    Err(_) => self.core.report(at, Report::BlockLost),
                }
            }
        }
        let port = CreatorPort::new(generation, self.flavors.clone(), self.core.clone());
        self.linked.creator.registered(port);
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
    match fast.try_inline(input) {
        Inline::Wrote | Inline::Handled => return Some(InputVerdict::Taken),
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

/// Core, as the creator's ports reach it.
#[derive(Debug)]
struct Core {
    say: mpsc::UnboundedSender<ToCore>,
    announcing: Mutex<BTreeMap<ExternalId, Announcing>>,
}

/// An announcement core has not answered.
#[derive(Debug)]
struct Announcing {
    generation: CreatorGeneration,
    io: Arc<dyn BlockIo>,
    answer: oneshot::Sender<Result<Announced, Refused>>,
}

impl Core {
    fn said(&self, message: FromCreator) {
        self.queue(ToCore::Said(message));
    }

    /// Queue a message. Nobody hears it once the link is gone.
    fn queue(&self, message: ToCore) {
        drop(self.say.send(message));
    }

    fn judged(&self, at: RunAt, operation: OperationId, verdict: InputVerdict) {
        self.report(at, Report::InputTaken { operation, verdict });
    }

    fn waiting(&self) -> std::sync::MutexGuard<'_, BTreeMap<ExternalId, Announcing>> {
        let waiting = self.announcing.lock();
        waiting.unwrap_or_else(PoisonError::into_inner)
    }

    fn unsupported(&self, line: &str) {
        use phux_resource::creator::LineError;
        if let Err(LineError::Unsupported { what, request }) = ToCreator::from_line(line) {
            self.said(FromCreator::Unsupported { what, request });
        }
    }
}

impl CoreSide for Core {
    fn report(&self, at: RunAt, report: Report) {
        self.queue(ToCore::Reported(Reported { at, report }));
    }

    fn stream(&self, at: RunAt, output: &Tag) -> Arc<dyn StreamSide> {
        Arc::new(StreamOut {
            at,
            output: output.clone(),
            say: self.say.clone(),
        })
    }

    fn announce(
        &self,
        generation: CreatorGeneration,
        announce: Announce,
        io: Arc<dyn BlockIo>,
    ) -> Local<Result<Announced, Refused>> {
        let (answer, recv) = oneshot::channel();
        let waiting = Announcing {
            generation,
            io,
            answer,
        };
        self.waiting().insert(announce.external.clone(), waiting);
        self.said(FromCreator::BlockAnnounce {
            generation,
            announce: Box::new(announce),
        });
        Box::pin(async move {
            let answer = recv.await;
            answer.unwrap_or_else(|_| Err(Refused::new("core went away")))
        })
    }

    fn withdraw(&self, at: RunAt, why: Withdrawn) {
        self.said(FromCreator::BlockWithdraw { at, why });
    }

    fn rebind(&self, at: RunAt, bound_to: Option<BlockKey>, runs_in: Option<BlockRef>) {
        self.said(FromCreator::BlockRebind {
            at,
            bound_to,
            runs_in,
        });
    }

    fn list_done(&self, generation: CreatorGeneration) {
        self.said(FromCreator::ListDone { generation });
    }
}

#[derive(Debug)]
struct StreamOut {
    at: RunAt,
    output: Tag,
    say: mpsc::UnboundedSender<ToCore>,
}

impl StreamOut {
    fn add(&self, item: Item) {
        let report = Report::BlockOutput {
            output: self.output.clone(),
            item,
        };
        let at = self.at;
        drop(self.say.send(ToCore::Reported(Reported { at, report })));
    }
}

impl StreamSide for StreamOut {
    fn chunk(&self, seq: u64, body: Body) {
        self.add(Item::Chunk { seq, body });
    }

    fn cut(&self, why: CutWhy, cut: Cut) {
        self.add(Item::Cut { why, cut });
    }
}
