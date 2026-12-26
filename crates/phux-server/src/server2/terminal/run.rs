//! One program in a terminal.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use phux_agent_session::parent::AgentParent;
use phux_core::block::{BlockKey, Opaque, Outcome, RunId};
use phux_core::{ExitOutcome, ProcIdentity};
use phux_protocol::v2::host::TEXT;
use phux_protocol::v2::terminal::{
    CONVERSATION, Detail, GET_SCREEN, REPORT, USUAL_HISTORY, read_older,
};
use phux_protocol::wire::frame::{AgentEvent, ResourceLifecycle};
use phux_resource::creator::{
    Activity, Answer, AnswerVerdict, AskId, BlockIo, BlockPort, Call, CallFailed, Carried, CutWhy,
    Gone, Input, InputVerdict, Local, MAX_DIRECTORY_BYTES, OpenView, Refused, Size, Started,
    Status, Stop, StreamWriter, ViewFailed, ViewStart,
};
use phux_resource::event_sink::EventSource;
use phux_resource::{ResourceOutput, ResyncReason};
use phux_terminal_api::EngineBundle;
use phux_terminal_api::actor::{ResizeRequest, TerminalHandle, TerminalResource as _};
use phux_terminal_api::agent_detect::AgentDetectEvent;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::asks::{self, Calls, There, conversation, sent};
use super::branch::Branch;
use super::last::Last;
use super::left::Left;
use super::own::Own;
use super::picture::draw;
use super::question::Question;
use super::reader::{Speaker, agent_in_front};
use super::says::{Said, Says};
use super::signals::Signals;
use super::start::cells;
use super::text;
use super::typing;
use super::wants::Wants;
use super::{FROZEN, Runs, SCREEN, Terminals, VT, carry, found, lock, named, ready, screen};
use crate::server2::before;

/// What was last said of a program.
#[derive(Debug, Clone, Default)]
pub(super) struct Told {
    pub(super) status: Status,
    pub(super) detail: Detail,
    pub(super) last: Last,
}

/// What is known of a program before it is followed. All of it is empty for
/// one that just starts, but the directory.
#[derive(Debug, Default)]
pub(super) struct Before {
    pub(super) told: Told,
    pub(super) question: Question,
    pub(super) calls: Calls,
    pub(super) signals: Signals,
    /// See [`Run::session`].
    pub(super) session: Arc<AtomicBool>,
}

/// One program, and what draws it.
#[derive(Debug)]
pub(super) struct Run {
    key: (BlockKey, RunId),
    pub(super) port: BlockPort,
    terminal: TerminalHandle,
    typed: typing::Queue,
    question: Arc<Mutex<Question>>,
    pub(super) told: Arc<Mutex<Told>>,
    calls: Calls,
    signals: Signals,
    /// Takes what is said of the agent in it.
    agent: Option<AgentParent>,
    /// Its agent has a session that is open.
    session: Arc<AtomicBool>,
    proc: Option<ProcIdentity>,
    /// Ends the engine, and the program with it.
    token: CancellationToken,
    /// The program is gone.
    over: AtomicBool,
    /// What it last looked like, once it is over.
    last: Mutex<Option<Arc<Left>>>,
}

impl Run {
    /// Follow an engine that was just built. Its program runs already, and
    /// nothing it says is lost: the engine reads it only once this has
    /// subscribed.
    pub(super) fn begin(
        of: &Terminals,
        key: (BlockKey, RunId),
        engine: EngineBundle,
        port: BlockPort,
        before: Before,
    ) -> Result<Arc<Self>, String> {
        let Before {
            told,
            question,
            calls,
            signals,
            session,
        } = before;
        let terminal = engine.handle.terminal().map_err(|why| why.to_string())?;
        let screen = port.stream(SCREEN).map_err(|why| why.to_string())?;
        let (typed, queue) = typing::Queue::new();
        let settings = of.settings.now();
        let speaker = Speaker::default();
        let typing = typing::write(
            terminal.clone(),
            of.colors.clone(),
            port.clone(),
            speaker.clone(),
            queue,
        );
        let run = Arc::new(Self {
            key,
            port,
            terminal: terminal.clone(),
            typed,
            question: Arc::new(Mutex::new(question)),
            told: Arc::new(Mutex::new(told)),
            calls,
            signals,
            agent: engine.handle.companion::<AgentParent>().cloned(),
            session,
            proc: engine.proc,
            token: engine.token.clone(),
            over: AtomicBool::new(false),
            last: Mutex::new(None),
        });
        let follow = Follow {
            output: engine.handle.output.subscribe(),
            exit: engine.exit_notify,
            events: engine.events,
            found: engine.agent_state,
            branch: Branch::default(),
            own: Own::new(engine.program_status),
            speaker,
            says: Says::new(settings.notes.then_some(engine.program_note)),
            wants: Wants::new(engine.resume, engine.program_resume, &settings.restore),
            screen: Some(screen),
            run: run.clone(),
            runs: of.runs.clone(),
        };
        tokio::task::spawn_local(engine.run);
        tokio::task::spawn_local(typing);
        tokio::task::spawn_local(follow.all());
        Ok(run)
    }

    /// What starting it gave.
    pub(super) fn started(run: &Arc<Self>) -> Started {
        Started {
            io: run.clone(),
            fast: None,
            proc: run.proc,
        }
    }

    /// Write what its next run needs.
    fn keep(&self) {
        let saved = lock(&self.told).last.write();
        if let Some(saved) = saved {
            self.port.keep(saved);
        }
    }

    /// An agent says which conversation it has. It is written at once: nobody
    /// says it a second time.
    fn talks(&self, call: &Call) -> Result<Opaque, CallFailed> {
        let said = conversation(call)?;
        lock(&self.told).last.talks(said);
        self.keep();
        Ok(sent())
    }

    pub(super) fn is_over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }

    /// Take its terminal away.
    pub(super) fn let_go(&self) {
        self.token.cancel();
    }
}

/// Passes on what one engine says.
struct Follow {
    output: broadcast::Receiver<ResourceOutput>,
    exit: Option<oneshot::Receiver<ExitOutcome>>,
    events: EventSource,
    /// What the engine finds out about the program, while it does.
    found: Option<mpsc::Receiver<AgentDetectEvent>>,
    branch: Branch,
    own: Own,
    speaker: Speaker,
    says: Says,
    wants: Wants,
    /// Always there, but while it is moved past a picture.
    screen: Option<StreamWriter>,
    run: Arc<Run>,
    runs: Runs,
}

/// What an engine said after `last` and up to `after`, which is what a picture
/// stands for and nobody was sent yet. A copy is heard only in what a program
/// says, never in a picture. The engine said all of it before it drew. After a
/// gap there is nothing to go on from.
fn missed(
    output: &mut broadcast::Receiver<ResourceOutput>,
    mut last: u64,
    after: u64,
) -> Vec<bytes::Bytes> {
    let mut missed = Vec::new();
    while last < after {
        match output.try_recv() {
            Ok(ResourceOutput::Live { seq, .. }) if seq > last + 1 => break,
            Ok(ResourceOutput::Live { seq, bytes, .. }) if seq > last => {
                missed.push(bytes);
                last = seq;
            }
            // The picture is newer than whatever asked for one meanwhile.
            Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(_) => break,
        }
    }
    missed
}

/// The next one, and `None` once when no more come.
async fn next<T>(from: &mut Option<mpsc::Receiver<T>>) -> Option<T> {
    match from {
        Some(from) => from.recv().await,
        None => std::future::pending().await,
    }
}

impl Follow {
    /// Tell where it starts, since a short program is over before anyone looks,
    /// or what the server process before knew, when there was one.
    fn say_first(&self) {
        let status = self.own.over(&lock(&self.run.told));
        if status != Status::default() {
            self.run.port.status(status);
        }
        let open = lock(&self.run.question).open().cloned();
        if let Some(ask) = open {
            self.run.port.ask(ask);
        }
    }

    /// What the program says of itself, which is known before anyone hears it.
    async fn says_itself(&self) {
        let name = self.own.name();
        self.speaker.says(&self.run.terminal, name).await;
        self.tell(lock(&self.run.told));
    }

    async fn all(mut self) {
        if self.own.name().is_some() {
            self.says_itself().await;
        }
        self.say_first();
        let mut exit = self.exit.take();
        let outcome = loop {
            let exited = async {
                match &mut exit {
                    Some(exit) => exit.await.ok(),
                    None => std::future::pending().await,
                }
            };
            let due = lock(&self.run.told).last.due();
            let owed = async {
                match due {
                    Some(due) => tokio::time::sleep_until(due).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                said = self.output.recv() => match said {
                    Ok(ResourceOutput::Live { seq, bytes, .. }) => self.live(seq, bytes).await,
                    Ok(ResourceOutput::Resync { reason: ResyncReason::Resize, .. }) => {
                        self.redraw(CutWhy::Resized).await;
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        self.redraw(CutWhy::Restarted).await;
                    }
                    Err(broadcast::error::RecvError::Closed) => break None,
                },
                outcome = exited => break outcome,
                Some(said) = self.events.recv() => self.event(said.event),
                found = next(&mut self.found) => self.found(found).await,
                name = self.branch.next() => self.is_on(name),
                () = self.own.next() => self.says_itself().await,
                () = owed => self.run.keep(),
                due = self.says.due() => if self.says.tell(due, &self.run) {
                    self.tell_detail(lock(&self.run.told));
                },
                want = self.wants.next(&self.run.told) => want.note(&mut lock(&self.run.told).last),
            }
        };
        self.end(outcome).await;
    }

    async fn live(&mut self, seq: u64, bytes: bytes::Bytes) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        // The engine and the stream count alike, so a picture needs no
        // translation. What a picture had already comes again after it.
        if seq == screen.seq() + 1 {
            screen.write(bytes);
        } else if seq > screen.seq() {
            self.redraw(CutWhy::Restarted).await;
        }
    }

    /// Start over for everyone.
    async fn redraw(&mut self, why: CutWhy) {
        let Some(cut) = draw(&self.run.terminal, USUAL_HISTORY).await else {
            return;
        };
        if let Some(mut screen) = self.screen.take() {
            for bytes in missed(&mut self.output, screen.seq(), cut.after) {
                screen.write(bytes);
            }
            let screen = screen.after(cut.after);
            screen.cut(why, cut);
            self.screen = Some(screen);
        }
    }

    async fn found(&mut self, found: Option<AgentDetectEvent>) {
        let Some(found) = found else {
            self.found = None;
            return;
        };
        if let AgentDetectEvent::AskSentinel(asked) = found {
            let agent = agent_in_front(&self.run.terminal).await;
            let (over, ask) = lock(&self.run.question).asks(asked, agent);
            self.withdraw(over);
            if let Some(ask) = ask {
                self.run.port.ask(ask);
            }
            return;
        }
        if let AgentDetectEvent::Settled(folder) = found {
            return self.branch.settled(folder);
        }
        let mut told = lock(&self.run.told);
        if let Some(activity) = found::tell(&mut told.detail, found) {
            let session = self.run.session.load(Ordering::Relaxed);
            let over = lock(&self.run.question).agent_is(activity, session);
            told.status.activity = activity;
            self.withdraw(over);
        }
        self.tell_detail(told);
    }

    fn withdraw(&self, over: Option<AskId>) {
        if let Some(over) = over {
            self.run.port.withdraw_ask(&over);
        }
    }

    fn is_on(&self, branch: Option<String>) {
        let mut told = lock(&self.run.told);
        let occupant = told.detail.occupant.get_or_insert_default();
        if occupant.branch == branch {
            return;
        }
        occupant.branch = branch;
        self.tell_detail(told);
    }

    fn tell_detail(&self, mut told: MutexGuard<'_, Told>) {
        told.status.detail = serde_json::to_value(&told.detail).ok();
        self.withdraw(lock(&self.run.question).close_if_gone());
        self.tell(told);
    }

    fn tell(&self, told: MutexGuard<'_, Told>) {
        let status = self.own.over(&told);
        drop(told);
        self.run.port.status(status);
    }

    fn event(&mut self, event: AgentEvent) {
        let mut told = lock(&self.run.told);
        match event {
            AgentEvent::TitleChanged { title } => told.status.title = found::line(&title),
            AgentEvent::CwdChanged { cwd } => {
                let fits = cwd.len() <= MAX_DIRECTORY_BYTES;
                if fits {
                    told.last.moved(cwd.clone());
                }
                told.status.directory = fits.then(|| cwd.into());
            }
            AgentEvent::Bell => return self.says.ring(),
            AgentEvent::CommandStarted => return self.says.command(Said::Started),
            AgentEvent::CommandFinished { exit_code } => {
                return self.says.command(Said::Finished { exit_code });
            }
            AgentEvent::TerminalControl { lifecycle, .. } => {
                let is_frozen = lifecycle == ResourceLifecycle::Frozen;
                told.status.note = is_frozen.then(|| FROZEN.to_owned());
            }
            _ => return,
        }
        self.tell(told);
    }

    /// What is gone is not frozen.
    fn thawed(&self) {
        let mut told = lock(&self.run.told);
        if told.status.note.take().is_some() {
            self.tell(told);
        }
    }

    /// The program is gone. Its last picture stays as long as its block does,
    /// and everything else goes.
    async fn end(mut self, outcome: Option<ExitOutcome>) {
        while let Some(said) = self.events.try_recv() {
            self.event(said.event);
        }
        self.thawed();
        let asked = lock(&self.run.question).close();
        if let Some(ask) = asked {
            self.run.port.withdraw_ask(&ask);
        }
        self.says.rest(&self.run);
        self.run.keep();
        self.redraw(CutWhy::Final).await;
        let last = Left::of(&self.run.terminal).await;
        *lock(&self.run.last) = last;
        self.run.over.store(true, Ordering::Relaxed);
        self.run.token.cancel();
        // Its block still holds this.
        lock(&self.runs).remove(&self.run.key);
        self.run.port.ended(match outcome {
            Some(ExitOutcome {
                signal: Some(signal),
                ..
            }) => Outcome::Signaled { signal },
            Some(ExitOutcome {
                status: Some(code), ..
            }) => Outcome::Exited { code },
            _ => Outcome::Unobserved,
        });
    }
}

impl BlockIo for Run {
    fn input(&self, input: Input) -> Option<InputVerdict> {
        if self.is_over() {
            return Some(InputVerdict::NotTaken);
        }
        self.typed.take(&input)
    }

    fn resize(&self, size: Size) -> Result<(), Refused> {
        let (cols, rows) = cells(size)?;
        let asked = ResizeRequest {
            cols,
            rows,
            cell_px: size.cell,
            resync_clients: true,
            resync_only: false,
            resync_for: None,
        };
        let told = self.terminal.resize.try_send(asked);
        told.map_err(|_| Refused::new("its program is gone"))
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        if call.method.as_str() == GET_SCREEN {
            if let Some(left) = &*lock(&self.last) {
                return left.call(call);
            }
            return Box::pin(screen::answer(self.terminal.clone(), call));
        }
        if call.method.as_str() == TEXT {
            let left = lock(&self.last).clone();
            return left.map_or_else(
                || text::read(self.terminal.clone(), call.clone()),
                |left| left.call(call.clone()),
            );
        }
        if asks::is_one(&call) {
            let (calls, question) = (self.calls.clone(), self.question.clone());
            let (port, terminal) = (self.port.clone(), self.terminal.clone());
            let there = There {
                waits: lock(&self.told).status.activity == Activity::NeedsYou,
                session: self.session.load(Ordering::Relaxed),
                agent: None,
            };
            return Box::pin(async move {
                let there = there.seen_for(&call, &terminal).await;
                asks::answer(&calls, &question, &port, &call, there)
            });
        }
        if self.is_over() {
            return ready(Err(Refused::new("its program is gone").into()));
        }
        if call.method.as_str() == REPORT {
            let went_on = asks::went_on(self.question.clone(), self.port.clone());
            let (agent, session) = (self.agent.clone(), self.session.clone());
            return Box::pin(super::report::answer(agent, session, went_on, call));
        }
        if call.method.as_str() == CONVERSATION {
            return ready(self.talks(&call));
        }
        Box::pin(
            self.signals
                .clone()
                .call(self.terminal.clone(), self.typed.clone(), call),
        )
    }

    fn answer(&self, answer: Answer) -> Local<AnswerVerdict> {
        if self.is_over() {
            return ready(AnswerVerdict::TooLate);
        }
        let (question, typed) = (self.question.clone(), self.typed.clone());
        let terminal = self.terminal.clone();
        Box::pin(async move {
            let front = agent_in_front(&terminal).await;
            lock(&question).answer(&answer, &typed, front)
        })
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        if self.is_over() {
            let left = lock(&self.last).clone();
            return left.map_or_else(|| ready(Ok(None)), |left| left.carry());
        }
        let (typed, terminal) = (self.typed.clone(), self.terminal.clone());
        let (question, told) = (self.question.clone(), self.told.clone());
        let (calls, signals) = (self.calls.clone(), self.signals.clone());
        Box::pin(carry::carry(
            typed, terminal, question, told, calls, signals,
        ))
    }

    fn save(&self) -> Local<Result<Option<Opaque>, Refused>> {
        ready(Ok(None))
    }

    /// The program is told as if its terminal were closed, and what it says
    /// and shows until it is gone is still seen.
    fn stop(&self, how: Stop) {
        if self.is_over() {
            return;
        }
        let Some(proc) = self.proc else {
            self.token.cancel();
            return;
        };
        match how {
            Stop::Now => before::end(&proc, true),
            Stop::Ask { within_ms } => {
                let within = Duration::from_millis(within_ms.into());
                before::end_within(proc, within, self.token.clone());
            }
        }
    }

    fn closed(&self, gone: Gone) {
        self.stop(gone.how);
    }

    fn view(&self, open: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        let left = lock(&self.last).clone();
        if let Some(left) = left {
            return left.view(open);
        }
        if !open.formats.contains(&named(VT)) {
            return ready(Err(ViewFailed::NoFormat));
        }
        let older = open.up.and_then(|up| read_older(&up));
        let lines = older.unwrap_or(USUAL_HISTORY);
        let terminal = self.terminal.clone();
        Box::pin(async move {
            let drawn = draw(&terminal, lines).await;
            let cut = drawn.ok_or_else(|| ViewFailed::Refused {
                why: "it can't be drawn".to_owned(),
            })?;
            Ok(ViewStart::Shared { cut, adapt: None })
        })
    }
}

#[cfg(test)]
mod tests;
