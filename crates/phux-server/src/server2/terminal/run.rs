//! One program in a terminal.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use phux_core::block::{BlockKey, Opaque, Outcome, RunId};
use phux_core::{ExitOutcome, ProcIdentity};
use phux_protocol::caps::ImageProtocolSet;
use phux_protocol::v2::host::TEXT;
use phux_protocol::v2::terminal::{Detail, GET_SCREEN, USUAL_HISTORY, read_older};
use phux_protocol::wire::frame::{AgentEvent, ResourceLifecycle};
use phux_resource::creator::{
    Answer, AnswerVerdict, BlockIo, BlockPort, Call, CallFailed, Carried, Cut, CutWhy, Gone, Input,
    InputVerdict, Local, MAX_DIRECTORY_BYTES, OpenView, Refused, Size, SizeUnit, Started, Status,
    Stop, StreamWriter, ViewFailed, ViewStart,
};
use phux_resource::event_sink::EventSource;
use phux_resource::{ResourceOutput, ResyncReason};
use phux_terminal_api::EngineBundle;
use phux_terminal_api::actor::{
    ProcessFacetRequest, ResizeRequest, SnapshotRequest, TerminalHandle, TerminalResource as _,
};
use phux_terminal_api::agent_detect::AgentDetectEvent;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::branch::Branch;
use super::last::Last;
use super::question::Question;
use super::says::Says;
use super::signals::Signals;
use super::start::cells;
use super::text;
use super::typing;
use super::{FROZEN, Runs, SCREEN, Terminals, VT, carry, found, lock, named, ready, screen};
use crate::server2::before;

/// A picture has a multiple of this many lines of history, so that few are
/// tried until one fits.
const HISTORY_STEP: u32 = 1000;

/// Most lines of history in any picture.
const MOST_HISTORY: u32 = 128 * HISTORY_STEP;

/// How often the most that fits is looked for once something does.
const CLOSER: u32 = 3;

/// Most bytes in a picture.
const PICTURE_BYTES: usize = 8 * 1024 * 1024;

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
    pub(super) signals: Signals,
}

/// One program, and what draws it.
#[derive(Debug)]
pub(super) struct Run {
    key: (BlockKey, RunId),
    port: BlockPort,
    terminal: TerminalHandle,
    typed: typing::Queue,
    question: Arc<Mutex<Question>>,
    told: Arc<Mutex<Told>>,
    signals: Signals,
    proc: Option<ProcIdentity>,
    /// Ends the engine, and the program with it.
    token: CancellationToken,
    /// The program is gone.
    over: AtomicBool,
    /// What it last looked like, once it is over.
    last: Mutex<Option<Ended>>,
}

/// What an ended program leaves to look at.
#[derive(Debug)]
struct Ended {
    usual: Cut,
    /// With all the history that fits, when the usual one leaves some out.
    whole: Option<Cut>,
}

impl Ended {
    async fn of(terminal: &TerminalHandle) -> Option<Self> {
        let usual = draw(terminal, USUAL_HISTORY).await?;
        let whole = if usual.leaves_out {
            draw(terminal, 0).await
        } else {
            None
        };
        Some(Self { usual, whole })
    }

    /// The one that has so many lines of history, 0 for all.
    fn with(&self, lines: u32) -> Cut {
        let is_usual = (1..=USUAL_HISTORY).contains(&lines);
        let whole = self.whole.as_ref().filter(|_| !is_usual);
        whole.unwrap_or(&self.usual).clone()
    }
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
            signals,
        } = before;
        let terminal = engine.handle.terminal().map_err(|why| why.to_string())?;
        let screen = port.stream(SCREEN).map_err(|why| why.to_string())?;
        let (typed, queue) = typing::Queue::new();
        let typing = typing::write(terminal.clone(), of.colors.clone(), port.clone(), queue);
        let run = Arc::new(Self {
            key,
            port,
            terminal: terminal.clone(),
            typed,
            question: Arc::new(Mutex::new(question)),
            told: Arc::new(Mutex::new(told)),
            signals,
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
            says: Says::new(of.notes.then_some(engine.program_note)),
            screen: Some(screen),
            run: run.clone(),
            runs: of.runs.clone(),
        };
        tokio::task::spawn_local(engine.run);
        tokio::task::spawn_local(typing);
        tokio::task::spawn_local(follow.all());
        Ok(run)
    }

    /// Tell where it starts, since a short program is over before anyone looks,
    /// or what the server process before knew, when there was one.
    fn say_first(&self) {
        let status = lock(&self.told).status.clone();
        if status != Status::default() {
            self.port.status(status);
        }
        let open = lock(&self.question).open().cloned();
        if let Some(ask) = open {
            self.port.ask(ask);
        }
    }

    /// What starting it gave.
    pub(super) fn started(run: &Arc<Self>) -> Started {
        Started {
            io: run.clone(),
            fast: None,
            proc: run.proc,
        }
    }

    pub(super) fn is_over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }

    /// Take its terminal away.
    pub(super) fn let_go(&self) {
        self.token.cancel();
    }
}

/// What a terminal looks like now with so many lines of history, 0
/// for all, or with as many as fit. Images go only when no history is left to
/// leave out.
async fn draw(terminal: &TerminalHandle, lines: u32) -> Option<Cut> {
    let steps = match lines {
        0 => MOST_HISTORY,
        lines => lines.clamp(USUAL_HISTORY, MOST_HISTORY),
    }
    .div_ceil(HISTORY_STEP);
    if let Some(drawn) = draw_most(terminal, steps, ImageProtocolSet::all()).await {
        return Some(drawn);
    }
    let drawn = draw_most(terminal, steps, ImageProtocolSet::new()).await;
    if drawn.is_some() {
        tracing::warn!(
            "the images of a terminal are too large for a picture of it and are left out"
        );
    }
    drawn
}

/// What it looks like with these images and at most so many steps of history.
async fn draw_most(terminal: &TerminalHandle, steps: u32, images: ImageProtocolSet) -> Option<Cut> {
    let (mut fits, mut not) = (steps, steps + 1);
    let mut bare = None;
    let mut best = loop {
        if fits == 0 {
            return bare;
        }
        if let Some(drawn) = draw_with(terminal, Some(fits * HISTORY_STEP), images).await {
            break drawn;
        }
        if bare.is_none() {
            // Less history is no help where the screen alone does not fit.
            bare = Some(draw_with(terminal, None, images).await?);
        }
        not = fits;
        fits /= 2;
    };
    for _ in 0..CLOSER {
        let middle = fits.midpoint(not);
        if middle == fits {
            break;
        }
        match draw_with(terminal, Some(middle * HISTORY_STEP), images).await {
            Some(drawn) => (best, fits) = (drawn, middle),
            None => not = middle,
        }
    }
    Some(best)
}

/// What it looks like with exactly so many lines of history, if that fits.
async fn draw_with(
    terminal: &TerminalHandle,
    lines: Option<u32>,
    images: ImageProtocolSet,
) -> Option<Cut> {
    let (reply, answer) = oneshot::channel();
    let asked = SnapshotRequest {
        scrollback: lines,
        image_protocols: images,
        max_bytes: PICTURE_BYTES,
        max_frames: usize::MAX,
        chunk_bytes: PICTURE_BYTES,
        reply,
    };
    terminal.snapshot.send(asked).await.ok()?;
    let (drawn, after) = match answer.await.ok()? {
        Ok(drawn) => drawn,
        Err(why) => {
            tracing::debug!(%why, ?lines, "a terminal can't be drawn so");
            return None;
        }
    };
    let mut body = drawn.scrollback;
    body.extend_from_slice(&drawn.bytes);
    Some(Cut {
        format: named(VT),
        size: Some(Size {
            width: drawn.cols.into(),
            height: drawn.rows.into(),
            unit: SizeUnit::Cells,
            cell: None,
        }),
        after,
        leaves_out: drawn.leaves_out,
        body: body.into(),
    })
}

/// Whether the program the terminal was started with is the one that reads what
/// is typed, as the system has it now. When nobody can say, it may be.
async fn is_child_in_front(terminal: &TerminalHandle) -> bool {
    let (reply, process) = oneshot::channel();
    let asked = terminal.process.send(ProcessFacetRequest { reply }).await;
    let Some(process) = asked.ok().and(process.await.ok()) else {
        return true;
    };
    let child = process.child.map(|child| child.pid);
    child.is_some() && process.foreground.map(|front| front.pgid) == child
}

/// Passes on what one engine says.
struct Follow {
    output: broadcast::Receiver<ResourceOutput>,
    exit: Option<oneshot::Receiver<ExitOutcome>>,
    events: EventSource,
    /// What the engine finds out about the program, while it does.
    found: Option<mpsc::Receiver<AgentDetectEvent>>,
    branch: Branch,
    says: Says,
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
    async fn all(mut self) {
        self.run.say_first();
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
                found = next(&mut self.found) => self.found(found),
                name = self.branch.next() => self.is_on(name),
                () = owed => self.keep(),
                due = self.says.due() => self.says.tell(due, &self.run.port),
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

    fn found(&mut self, found: Option<AgentDetectEvent>) {
        let Some(found) = found else {
            self.found = None;
            return;
        };
        if let AgentDetectEvent::AskSentinel(asked) = found {
            let (over, ask) = lock(&self.run.question).asks(asked);
            if let Some(over) = over {
                self.run.port.withdraw_ask(&over);
            }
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
            told.status.activity = activity;
        }
        self.tell_detail(told);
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
        if let Some(occupant) = &told.detail.occupant {
            lock(&self.run.question).occupied(occupant);
        }
        self.run.port.status(told.status.clone());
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
            AgentEvent::TerminalControl { lifecycle, .. } => {
                let is_frozen = lifecycle == ResourceLifecycle::Frozen;
                told.status.note = is_frozen.then(|| FROZEN.to_owned());
            }
            _ => return,
        }
        self.run.port.status(told.status.clone());
    }

    /// What is gone is not frozen.
    fn thawed(&self) {
        let mut told = lock(&self.run.told);
        if told.status.note.take().is_some() {
            self.run.port.status(told.status.clone());
        }
    }

    /// Write where it is, for its next run.
    fn keep(&self) {
        let saved = lock(&self.run.told).last.write();
        if let Some(saved) = saved {
            self.run.port.keep(saved);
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
        self.says.rest(&self.run.port);
        self.keep();
        self.redraw(CutWhy::Final).await;
        let last = Ended::of(&self.run.terminal).await;
        *lock(&self.run.last) = last;
        self.run.over.store(true, Ordering::Relaxed);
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
            return Box::pin(screen::answer(self.terminal.clone(), call));
        }
        if call.method.as_str() == TEXT {
            return Box::pin(text::read(self.terminal.clone(), call));
        }
        if self.is_over() {
            return ready(Err(Refused::new("its program is gone").into()));
        }
        Box::pin(self.signals.clone().call(self.terminal.clone(), call))
    }

    fn answer(&self, answer: Answer) -> Local<AnswerVerdict> {
        if self.is_over() {
            return ready(AnswerVerdict::TooLate);
        }
        let (question, typed) = (self.question.clone(), self.typed.clone());
        let terminal = self.terminal.clone();
        Box::pin(async move {
            let is_back = is_child_in_front(&terminal).await;
            lock(&question).answer(&answer, &typed, is_back)
        })
    }

    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        if self.is_over() {
            return ready(Ok(None));
        }
        let (typed, terminal) = (self.typed.clone(), self.terminal.clone());
        let (question, told) = (self.question.clone(), self.told.clone());
        let signals = self.signals.clone();
        Box::pin(carry::carry(typed, terminal, question, told, signals))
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
                before::end(&proc, false);
                let token = self.token.clone();
                tokio::task::spawn_local(async move {
                    let within = Duration::from_millis(within_ms.into());
                    if tokio::time::timeout(within, token.cancelled())
                        .await
                        .is_err()
                    {
                        before::end(&proc, true);
                    }
                });
            }
        }
    }

    fn closed(&self, gone: Gone) {
        self.stop(gone.how);
    }

    fn view(&self, open: OpenView) -> Local<Result<ViewStart, ViewFailed>> {
        if !open.formats.contains(&named(VT)) {
            return ready(Err(ViewFailed::NoFormat));
        }
        let older = open.up.and_then(|up| read_older(&up));
        let lines = older.unwrap_or(USUAL_HISTORY);
        let last = lock(&self.last).as_ref().map(|last| last.with(lines));
        let terminal = self.terminal.clone();
        Box::pin(async move {
            let drawn = match last {
                Some(last) => Some(last),
                None => draw(&terminal, lines).await,
            };
            let cut = drawn.ok_or_else(|| ViewFailed::Refused {
                why: "it can't be drawn".to_owned(),
            })?;
            Ok(ViewStart::Shared { cut, adapt: None })
        })
    }
}

#[cfg(test)]
mod tests;
