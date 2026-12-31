//! One program in a terminal.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use phux_agent_session::parent::{AgentParent, AgentParentRequest};
use phux_core::block::{BlockKey, Opaque, Outcome, RunId};
use phux_core::{ExitOutcome, ProcIdentity};
use phux_protocol::v2::terminal::{Detail, USUAL_HISTORY};
use phux_protocol::wire::frame::{AgentEvent, ReportedAgentState, ResourceLifecycle};
use phux_resource::ResourceOutput;
use phux_resource::creator::{
    Activity, AskId, BlockPort, Call, CallFailed, CutWhy, MAX_DIRECTORY_BYTES, Started, Status,
    StreamWriter,
};
use phux_terminal_api::EngineBundle;
use phux_terminal_api::actor::{TerminalHandle, TerminalResource as _};
use phux_terminal_api::agent_detect::{AgentDetectEvent, is_ask_title};
use phux_terminal_api::handoff::{self, ProcessHandoff, UpgradeHandleRequest};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::asks::{Calls, conversation, sent, watch};
use super::branch::Branch;
use super::carry::Turns;
use super::doubt::Asked;
use super::last::Last;
use super::left::Left;
use super::own::Own;
use super::picture::draw;
use super::question::Question;
use super::reader::{Speaker, agent_in_front, leader};
use super::says::{Said, Says};
use super::signals::Signals;
use super::typing;
use super::wants::Wants;
use super::{FROZEN, Runs, SCREEN, Terminals, found, lock};

/// What was last said of a program.
#[derive(Debug, Clone, Default)]
pub(super) struct Told {
    pub(super) status: Status,
    pub(super) detail: Detail,
    pub(super) last: Last,
    /// What the program says itself that it does, which counts more than what
    /// was found out.
    pub(super) says: Option<Activity>,
    pub(super) prompted: Prompted,
}

/// Whether a program typed there since it was found out what its agent does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Prompted {
    #[default]
    No,
    Yes,
    /// And a hook spoke after that.
    Answered,
}

impl Told {
    /// Whether it waits for a person.
    pub(super) fn waits(&self) -> bool {
        self.says.unwrap_or(self.status.activity) == Activity::NeedsYou
    }

    /// Its agent was found to do this.
    fn found(&mut self, activity: Activity) {
        let is_same = self.status.activity == activity;
        if is_same && self.prompted == Prompted::Answered {
            *self.detail.said_again.get_or_insert_default() += 1;
        }
        if !is_same || self.prompted == Prompted::Answered {
            self.prompted = Prompted::No;
        }
    }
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
    turns: Turns,
    proc: Option<ProcIdentity>,
    asked: Asked,
    /// Ends the engine, and the program with it.
    token: CancellationToken,
    /// The block is gone, so nobody looks at what the program leaves.
    closed: AtomicBool,
    /// Cancelled once the program is gone.
    over: CancellationToken,
    /// What it last looked like, once it is over.
    last: Arc<Mutex<Option<Arc<Left>>>>,
}

impl Run {
    pub(super) const fn key(&self) -> (BlockKey, RunId) {
        self.key
    }

    /// What it is now, while its program goes on here.
    pub(super) async fn copy(&self, copied: bool) -> Option<ProcessHandoff> {
        let (reply, copy) = oneshot::channel();
        let wants = handoff::Wants::Copy { copied };
        let asked = (self.terminal.upgrade).send(UpgradeHandleRequest { wants, reply });
        asked.await.ok()?;
        copy.await.ok()
    }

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
        let (typed, queue) = typing::Queue::new(terminal.ordered_input.clone());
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
            turns: of.turns.clone(),
            proc: engine.proc,
            asked: Asked::default(),
            token: engine.token.clone(),
            closed: AtomicBool::new(false),
            over: CancellationToken::new(),
            last: Arc::default(),
        });
        let follow = Follow {
            output: engine.handle.output.subscribe(),
            exit: engine.exit_notify,
            events: engine.events,
            found: engine.agent_state,
            branch: Branch::default(),
            own: Own::new(engine.program_status, run.session.clone()),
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
        watch(&run.question, &run.port);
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

    /// Until there is something to [keep](Self::keep).
    async fn owed(&self) {
        let due = lock(&self.told).last.due();
        let renamed = lock(&self.question).renamed.clone();
        tokio::select! {
            () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {}
            // At once: a server that ends takes no last word.
            () = renamed.notified() => {
                let names = lock(&self.question).names();
                lock(&self.told).last.asked(names);
            }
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

    /// Say again what an agent said to the server process before. It stands as
    /// before, unless the screen says something else by now.
    pub(super) fn still(&self) {
        let activity = lock(&self.told).status.activity;
        let state = match activity {
            Activity::NeedsYou => ReportedAgentState::Blocked,
            Activity::Done => ReportedAgentState::Done,
            _ => return,
        };
        if let Some(agent) = &self.agent {
            let (reply, _) = oneshot::channel();
            let _ = agent.mailbox.try_send(AgentParentRequest::ReportState {
                state,
                holds: true,
                reply,
            });
        }
    }

    pub(super) fn is_over(&self) -> bool {
        self.over.is_cancelled()
    }

    /// The process group that has its terminal.
    pub(super) async fn leader(&self) -> Option<i32> {
        leader(&self.terminal).await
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
    events: mpsc::Receiver<AgentEvent>,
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
        let mut told = lock(&self.run.told);
        told.says = self.own.activity(&told.detail);
        let mut question = lock(&self.run.question);
        let over = match told.says {
            Some(activity) => question.agent_says(activity),
            // It says no more, so what was found out counts again.
            None => question.agent_is(told.status.activity),
        };
        drop(question);
        self.withdraw(over);
        self.tell(told);
    }

    async fn all(mut self) {
        let says = self.own.activity(&lock(&self.run.told).detail);
        if says.is_some() {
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
            tokio::select! {
                biased;
                said = self.output.recv() => match said {
                    Ok(ResourceOutput::Live { seq, bytes, .. }) => self.live(seq, bytes).await,
                    Ok(ResourceOutput::Resized) => {
                        self.redraw(CutWhy::Resized).await;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        self.redraw(CutWhy::Restarted).await;
                    }
                    Err(broadcast::error::RecvError::Closed) => break None,
                },
                outcome = exited => break outcome,
                Some(said) = self.events.recv() => self.event(said),
                found = next(&mut self.found) => self.found(found).await,
                name = self.branch.next() => self.is_on(name),
                () = self.own.next() => self.says_itself().await,
                () = self.run.owed() => self.run.keep(),
                due = self.says.due() => if self.says.tell(due, &self.run) {
                    self.tell_detail(lock(&self.run.told));
                },
                want = self.wants.next(&self.run.told) => want.note(&mut lock(&self.run.told).last),
            }
        };
        let run = &self.run;
        run.asked.or_the_system(outcome, &run.token).await;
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
        let had = told.detail.clone();
        let activity = found::tell(&mut told.detail, found);
        // What it said counts no more once it is gone.
        told.says = self.own.activity(&told.detail);
        if let Some(activity) = activity {
            told.found(activity);
            told.status.activity = activity;
            if told.says.is_none() {
                let over = lock(&self.run.question).agent_is(activity);
                self.withdraw(over);
            }
        }
        if let Some(agent) = &self.run.agent {
            found::mark_start(&had, &told.detail, agent);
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
            // A question is told of by itself. The work keeps its name meanwhile.
            AgentEvent::TitleChanged { title } if is_ask_title(&title) => return,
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
        while let Ok(said) = self.events.try_recv() {
            self.event(said);
        }
        self.thawed();
        let asked = lock(&self.run.question).close();
        if let Some(ask) = asked {
            self.run.port.withdraw_ask(&ask);
        }
        if self.says.rest(&self.run) {
            self.tell_detail(lock(&self.run.told));
        }
        self.run.keep();
        self.redraw(CutWhy::Final).await;
        if !self.run.closed.load(Ordering::Relaxed) {
            // It draws all the history, which takes a while.
            let last = Left::of(&self.run.terminal).await;
            *lock(&self.run.last) = last;
        }
        self.run.over.cancel();
        self.run.token.cancel();
        // Whoever holds the block still holds this.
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

mod io;
#[cfg(test)]
mod tests;
