//! A creator built into the server.
//!
//! [`Linked`] is the registry's end of it: what the registry says becomes
//! calls on the creator, and what the creator says through its ports waits in
//! [`Said`] until the server hands it to the registry. Neither ever calls
//! into the other, so a creator may use a port from inside any call.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use phux_core::block::{BlockKey, BlockRef, CreatorGeneration, ExternalId, FlavorName, RunId};
use phux_resource::creator::{
    Announce, Announced, AnswerVerdict, Answered, BlockIo, BlockPort, Body, CallFailed, CoreSide,
    Creator, CreatorPort, Cut, CutWhy, Flavor, FromCreator, Gone, Input, InputVerdict, Item, Local,
    OpaqueText, Ready, Refused, Report, Reported, Resume, RunAt, Start, StartFailed, Started,
    StreamSide, Tag, ToCore, ToCreator, ViewFailed, ViewStart, Withdrawn,
};
use tokio::sync::{Notify, oneshot};

use super::{NotReading, Peer, QUEUED_BYTES, QUEUED_MESSAGES};

/// What a linked creator said and the registry has not heard yet.
///
/// It is bounded: one that says more than the server takes in is given up,
/// as a program that sends more than its credit is.
#[derive(Debug, Clone)]
pub struct Said(Arc<Queue>);

#[derive(Debug, Default)]
struct Queue {
    waiting: Mutex<Waiting>,
    added: Notify,
}

#[derive(Debug, Default)]
struct Waiting {
    messages: VecDeque<(ToCore, usize)>,
    bytes: usize,
    overrun: bool,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, message: ToCore) {
        let size = size_of(&message);
        let mut waiting = self.lock();
        let is_full = waiting.messages.len() >= QUEUED_MESSAGES
            || (waiting.bytes > 0 && waiting.bytes + size > QUEUED_BYTES);
        if is_full {
            waiting.overrun = true;
        } else if !waiting.overrun {
            waiting.bytes += size;
            waiting.messages.push_back((message, size));
        }
        drop(waiting);
        self.added.notify_one();
    }
}

impl Said {
    /// The next message, for [`super::Registry::hear`]. `None` once the
    /// creator said more than fits: its connection is over then
    /// ([`super::Registry::disconnected`]).
    pub async fn next(&self) -> Option<ToCore> {
        loop {
            {
                let mut waiting = self.0.lock();
                if let Some((message, size)) = waiting.messages.pop_front() {
                    waiting.bytes -= size;
                    return Some(message);
                }
                if waiting.overrun {
                    return None;
                }
            }
            self.0.added.notified().await;
        }
    }
}

/// About what a message takes in memory.
fn size_of(message: &ToCore) -> usize {
    let body = match message {
        ToCore::Reported(reported) => match &reported.report {
            Report::BlockOutput { item, .. } => match item {
                Item::Chunk { body, .. } => body.len(),
                Item::Cut { cut, .. } => cut.body.len(),
                Item::Record(record) => record.body.len(),
                Item::Snapshot(value) => value.body.len(),
            },
            Report::BlockKeep { saved } => saved.bytes.len(),
            Report::BlockEvent { body, .. } => body.bytes.len(),
            _ => 0,
        },
        ToCore::Said(said) => match said {
            FromCreator::BlockResult {
                answer: Answered::Ok(result),
                ..
            } => result.0.bytes.len(),
            FromCreator::BlockCut {
                answer: Answered::Ok(cut),
                ..
            } => cut.body.len(),
            FromCreator::BlockSaved {
                answer: Answered::Ok(Some(saved)),
                ..
            } => saved.0.bytes.len(),
            _ => 0,
        },
    };
    body + 256
}

/// The registry's end of a creator built into the server. It runs what the
/// creator awaits on the current [`LocalSet`](tokio::task::LocalSet). Clones
/// hold the same creator.
#[derive(Debug, Clone)]
pub struct Linked(Rc<Inner>);

#[derive(Debug)]
struct Inner {
    creator: Arc<dyn Creator>,
    flavors: Arc<[Arc<Flavor>]>,
    core: Arc<Core>,
    runs: RefCell<BTreeMap<(BlockKey, RunId), Held>>,
    /// What an earlier server process handed over.
    carried: RefCell<BTreeMap<(BlockKey, RunId), Resume>>,
}

/// One run the creator holds.
#[derive(Debug)]
struct Held {
    /// The registration it was given to. What names another was overtaken on
    /// its way.
    generation: CreatorGeneration,
    started: Started,
    /// How it was started. Nothing it announced has that.
    start: Option<Start>,
}

impl Linked {
    /// Hold `creator`, with the runs an earlier server process `carried`
    /// over, and register it: that is the first thing in what it says.
    #[must_use]
    pub fn new(
        creator: Arc<dyn Creator>,
        carried: BTreeMap<(BlockKey, RunId), Resume>,
        proof: Option<phux_resource::creator::Secret>,
    ) -> (Self, Said) {
        let queue = Arc::new(Queue::default());
        let declaration = creator.declare();
        let core = Arc::new(Core {
            queue: queue.clone(),
            announcing: Mutex::default(),
        });
        core.said(FromCreator::CreatorRegister {
            declaration: serde_json::to_value(&declaration).unwrap_or_default(),
            proof,
        });
        let inner = Inner {
            creator,
            flavors: declaration.flavors.into_iter().map(Arc::new).collect(),
            core,
            runs: RefCell::default(),
            carried: RefCell::new(carried),
        };
        (Self(Rc::new(inner)), Said(queue))
    }

    /// Ask every run for what must survive, as the server does before it
    /// replaces itself, and let go of the runs. It goes into [`Self::new`] of
    /// the next server process. What has nothing to carry is announced again,
    /// or it ends.
    pub async fn hand_over(&self) -> BTreeMap<(BlockKey, RunId), Resume> {
        let runs = std::mem::take(&mut *self.0.runs.borrow_mut());
        let mut all = BTreeMap::new();
        for (key, held) in runs {
            let carried = held.started.io.carry().await;
            if let (Ok(Some(carried)), Some(start)) = (carried, held.start) {
                all.insert(key, Resume { start, carried });
            }
        }
        all
    }
}

impl Peer for Linked {
    fn say(&self, message: ToCreator) -> Result<(), NotReading> {
        self.0.take(message);
        Ok(())
    }
}

/// An announcement core has not answered.
#[derive(Debug)]
struct Announcing {
    generation: CreatorGeneration,
    io: Arc<dyn BlockIo>,
    answer: oneshot::Sender<Result<Announced, Refused>>,
}

/// Core, as the creator's ports reach it: everything is queued.
#[derive(Debug)]
struct Core {
    queue: Arc<Queue>,
    announcing: Mutex<BTreeMap<ExternalId, Announcing>>,
}

impl Core {
    fn said(&self, message: FromCreator) {
        self.queue.add(ToCore::Said(message));
    }

    fn waiting(&self) -> MutexGuard<'_, BTreeMap<ExternalId, Announcing>> {
        let waiting = self.announcing.lock();
        waiting.unwrap_or_else(PoisonError::into_inner)
    }
}

impl CoreSide for Core {
    fn report(&self, at: RunAt, report: Report) {
        self.queue.add(ToCore::Reported(Reported { at, report }));
    }

    fn stream(&self, at: RunAt, output: &Tag) -> Arc<dyn StreamSide> {
        Arc::new(Stream {
            at,
            output: output.clone(),
            queue: self.queue.clone(),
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
            answer.unwrap_or_else(|_| Err(Refused::new("it was announced again meanwhile")))
        })
    }

    fn withdraw(&self, at: RunAt, why: Withdrawn) {
        self.said(FromCreator::BlockWithdraw { at, why });
    }

    fn withdraw_external(
        &self,
        generation: CreatorGeneration,
        external: ExternalId,
        why: Withdrawn,
    ) {
        self.said(FromCreator::BlockWithdrawExternal {
            generation,
            external,
            why,
        });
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
struct Stream {
    at: RunAt,
    output: Tag,
    queue: Arc<Queue>,
}

impl Stream {
    fn add(&self, item: Item) {
        let report = Report::BlockOutput {
            output: self.output.clone(),
            item,
        };
        let at = self.at;
        self.queue.add(ToCore::Reported(Reported { at, report }));
    }
}

impl StreamSide for Stream {
    fn chunk(&self, seq: u64, body: Body) {
        self.add(Item::Chunk { seq, body });
    }

    fn cut(&self, why: CutWhy, cut: Cut) {
        self.add(Item::Cut { why, cut });
    }
}

impl Inner {
    fn port(&self, at: RunAt, flavor: &FlavorName) -> Option<BlockPort> {
        let mut flavors = self.flavors.iter();
        let flavor = flavors.find(|known| known.name == *flavor)?.clone();
        Some(BlockPort::new(at, flavor, self.core.clone()))
    }

    fn io(&self, at: RunAt) -> Option<Arc<dyn BlockIo>> {
        let runs = self.runs.borrow();
        let held = runs.get(&(at.block, at.run));
        let held = held.filter(|held| held.generation == at.generation);
        held.map(|held| held.started.io.clone())
    }

    fn hold(&self, at: RunAt, started: Started, start: Option<Start>) {
        let generation = at.generation;
        let held = Held {
            generation,
            started,
            start,
        };
        self.runs.borrow_mut().insert((at.block, at.run), held);
    }

    /// Say something once `work` is done.
    fn later<T: 'static>(
        self: &Rc<Self>,
        work: Local<T>,
        say: impl FnOnce(&Self, T) -> FromCreator + 'static,
    ) {
        let this = self.clone();
        tokio::task::spawn_local(async move {
            let result = work.await;
            this.core.said(say(&this, result));
        });
    }

    fn take(self: &Rc<Self>, message: ToCreator) {
        match message {
            ToCreator::CreatorReady(ready) => {
                let this = self.clone();
                tokio::task::spawn_local(async move { this.ready(ready).await });
            }
            ToCreator::BlockStart { generation, start } => self.start(generation, *start),
            ToCreator::ReviewStart {
                request,
                flavor,
                saved,
            } => {
                let answer = self.creator.review(&flavor, &saved).into();
                self.core.said(FromCreator::StartReview { request, answer });
            }
            ToCreator::BlockAnnounced { external, answer } => {
                self.announced(&external, answer.into());
            }
            ToCreator::BlockInput { at, input } => self.input(at, input),
            ToCreator::BlockResize { at, size } => {
                // Whoever set it sees in the picture what became of it.
                drop(self.io(at).map(|io| io.resize(size)));
            }
            ToCreator::BlockRead(asked) | ToCreator::BlockCall(asked) => {
                let request = asked.request;
                let refused = || CallFailed::from(over());
                let work = match asked.of {
                    None => self.creator.call(asked.call),
                    Some(at) => match self.io(at) {
                        Some(io) => io.call(asked.call),
                        None => ready(Err(refused())),
                    },
                };
                self.later(work, move |_, result| FromCreator::BlockResult {
                    request,
                    answer: result.map(OpaqueText).into(),
                });
            }
            ToCreator::BlockView { request, at, view } => {
                let refused = || ViewFailed::Refused { why: over().why };
                let io = self.io(at);
                let work = io.map_or_else(|| ready(Err(refused())), |io| io.view(view));
                self.later(work, move |_, view| FromCreator::BlockCut {
                    request,
                    answer: shared(view).into(),
                });
            }
            ToCreator::BlockAnswer { at, answer } => {
                let (ask, operation) = (answer.ask.clone(), answer.operation);
                let io = self.io(at);
                let work =
                    io.map_or_else(|| ready(AnswerVerdict::TooLate), |io| io.answer(*answer));
                self.later(work, move |_, verdict| FromCreator::AnswerTaken {
                    at,
                    ask,
                    operation,
                    verdict,
                });
            }
            ToCreator::BlockSave { request, at } => {
                let io = self.io(at);
                let work = io.map_or_else(|| ready(Err(over())), |io| io.save());
                self.later(work, move |_, saved| FromCreator::BlockSaved {
                    request,
                    answer: saved.map(|saved| saved.map(OpaqueText)).into(),
                });
            }
            ToCreator::BlockStop { at, how } => {
                if let Some(io) = self.io(at) {
                    io.stop(how);
                }
            }
            ToCreator::BlockClosed { at, gone } => {
                let this = self.clone();
                tokio::task::spawn_local(async move { this.closed(at, gone).await });
            }
            // Another registration has the run now, so this one lets go of it.
            // It has one registration, so that is only ever an old one's.
            ToCreator::RunAnswered { .. }
            | ToCreator::CreatorRefused { .. }
            | ToCreator::CreatorReplaced
            | ToCreator::BlockReleased { .. }
            | ToCreator::Credit { .. }
            | ToCreator::Refused { .. }
            | ToCreator::Unsupported { .. } => {}
        }
    }

    /// Take back what was carried here, and only then say that the creator is
    /// registered: it says itself when its list is done.
    async fn ready(self: Rc<Self>, ready: Ready) {
        let generation = ready.generation;
        for run in &ready.runs {
            let key = (run.block.block, run.run);
            let Some(resume) = self.carried.borrow_mut().remove(&key) else {
                continue;
            };
            let at = RunAt {
                block: key.0,
                run: key.1,
                generation,
            };
            // The run is the creator's before it is asked, so what it says
            // meanwhile is heard.
            self.core.said(FromCreator::RunResumed { at, proc: None });
            if !self.resume(at, resume).await {
                self.core.report(at, Report::BlockLost);
            }
        }
        let port = CreatorPort::new(generation, self.flavors.clone(), self.core.clone());
        self.creator.registered(port);
    }

    async fn resume(&self, at: RunAt, resume: Resume) -> bool {
        let Some(port) = self.port(at, &resume.start.flavor) else {
            return false;
        };
        let start = resume.start.clone();
        let Ok(started) = self.creator.resume(resume, port).await else {
            return false;
        };
        let proc = started.proc;
        self.hold(at, started, Some(start));
        if proc.is_some() {
            self.core.said(FromCreator::RunResumed { at, proc });
        }
        true
    }

    /// End a run whose block is gone. One that was carried here is taken back
    /// first: it still runs, and only its creator can end it.
    async fn closed(self: Rc<Self>, at: RunAt, gone: Gone) {
        let key = (at.block, at.run);
        let carried = self.carried.borrow_mut().remove(&key);
        if let Some(resume) = carried {
            self.resume(at, resume).await;
        }
        let held = self.runs.borrow_mut().remove(&key);
        match held {
            Some(held) => held.started.io.closed(gone),
            None => self.core.report(at, Report::BlockLost),
        }
    }

    fn start(self: &Rc<Self>, generation: CreatorGeneration, start: Start) {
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
        let work = self.creator.start(start.clone(), port);
        self.later(work, move |this, result| match result {
            Ok(started) => {
                let proc = started.proc;
                this.hold(at, started, Some(start));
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
            self.hold(at, started, None);
        }
        drop(waiting.answer.send(answer));
    }

    fn input(&self, at: RunAt, input: Input) {
        let operation = input.operation;
        let verdict = self
            .io(at)
            .map_or(Some(InputVerdict::NotTaken), |io| io.input(input));
        // Without a verdict it says so itself, later.
        if let (Some(operation), Some(verdict)) = (operation, verdict) {
            let report = Report::InputTaken { operation, verdict };
            self.core.report(at, report);
        }
    }
}

fn over() -> Refused {
    Refused::new("that run is over")
}

fn ready<T: 'static>(value: T) -> Local<T> {
    Box::pin(std::future::ready(value))
}

/// The registry serves every viewer the same picture. One of its own needs
/// the server's viewers, which lane 3.3 connects.
fn shared(view: Result<ViewStart, ViewFailed>) -> Result<Cut, ViewFailed> {
    match view? {
        ViewStart::Shared { cut, .. } => Ok(cut),
        ViewStart::Own(_) => Err(ViewFailed::NoFormat),
    }
}
