//! All pages of one server.

use std::collections::{BTreeMap, VecDeque};
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use phux_core::block::{CreatorGeneration, Opaque, Outcome, RunState};
use phux_resource::creator::{
    CallFailed, FromCreator, Item, NewSnapshot, OpaqueText, Ready, RefusedCode, Report, Reported,
    Review, RunAnswer, RunAt, Secret, Start, StartFailed, StartSummary, Stop, Tag, ToCore,
    ToCreator,
};
use tokio::sync::mpsc;

use crate::browser::Settings;
use crate::declare::declaration;
use crate::door::{Door, NoDoor};
use crate::page::{self, Key, Order, Place, Said, Voice};

/// It ends itself once there was no page for this long.
const IDLE: Duration = Duration::from_secs(60);
/// A server that is away for longer does not come back to its pages.
const AWAY: Duration = Duration::from_secs(600);
const RETRY: Duration = Duration::from_millis(250);

/// A page that runs here.
#[derive(Debug)]
struct Held {
    orders: mpsc::UnboundedSender<Order>,
    /// Its newest pictures that no line has yet.
    pictures: BTreeMap<Tag, NewSnapshot>,
}

/// A page that nobody was told of yet, since the server was away.
#[derive(Debug)]
struct Ended(Key, Outcome);

struct Host {
    browser: Settings,
    /// Where the proof and the profiles are.
    folder: PathBuf,
    pages: BTreeMap<Key, Held>,
    ended: Vec<Ended>,
    said: mpsc::UnboundedSender<(Key, Said)>,
    generation: CreatorGeneration,
    /// Methods that wait for their answer, by the number the page knows. An
    /// answer to an earlier connection is no answer.
    asked: BTreeMap<u64, u32>,
    numbers: u64,
    /// Whose turn it is to send a picture.
    turns: VecDeque<Key>,
}

/// Hold the pages of the server at `socket` until none is left, each in the
/// browser that `browser` says.
///
/// # Errors
///
/// It cannot keep its files beside the socket, or the server says no.
pub async fn run(socket: &Path, browser: Settings) -> Result<(), String> {
    let folder = socket.with_file_name("pages");
    let broken = |why: std::io::Error| format!("{}: {why}", folder.display());
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .map_err(broken)?;
    let (said, mut pages) = mpsc::unbounded_channel();
    let mut host = Host {
        browser,
        folder,
        pages: BTreeMap::new(),
        ended: Vec::new(),
        said,
        generation: CreatorGeneration(0),
        asked: BTreeMap::new(),
        numbers: 0,
        turns: VecDeque::new(),
    };
    let all = tokio::task::LocalSet::new();
    let done = all.run_until(host.serve(socket, &mut pages)).await;
    all.run_until(host.close(&mut pages)).await;
    done
}

/// Why it stops.
enum Over {
    /// There is nothing left to do.
    Idle,
    /// Another one took its place.
    Replaced,
}

impl Host {
    async fn serve(
        &mut self,
        socket: &Path,
        pages: &mut mpsc::UnboundedReceiver<(Key, Said)>,
    ) -> Result<(), String> {
        let mut proof = self.proof();
        let mut away = Instant::now();
        loop {
            let register = FromCreator::CreatorRegister {
                declaration: declaration(),
                proof: proof.clone(),
            };
            let why = match Door::open(socket, register).await {
                Ok((door, ready)) => {
                    self.keep(&ready.proof)?;
                    proof = Some(ready.proof.clone());
                    match self.talk(door, &ready, pages).await {
                        Ok(Over::Idle | Over::Replaced) => return Ok(()),
                        Err(why) => {
                            away = Instant::now();
                            why
                        }
                    }
                }
                Err(why) => why,
            };
            match why {
                // It keeps nothing of this one any more.
                NoDoor::Refused(RefusedCode::Proof, _) if proof.is_some() => proof = None,
                NoDoor::Refused(_, why) => return Err(why),
                NoDoor::Away(why) => {
                    if !self.folder.exists() {
                        // No server can come back where there is no place for one.
                        return Err(why);
                    }
                    let waits = if self.pages.is_empty() {
                        IDLE / 6
                    } else {
                        AWAY
                    };
                    if away.elapsed() > waits {
                        return Err(why);
                    }
                    self.overhear(pages, RETRY).await;
                }
            }
        }
    }

    /// Go on for a while without a server.
    async fn overhear(
        &mut self,
        pages: &mut mpsc::UnboundedReceiver<(Key, Said)>,
        lasts: Duration,
    ) {
        let heard = async {
            while let Some((key, said)) = pages.recv().await {
                let outcome = match said {
                    Said::Over(outcome) => outcome,
                    Said::Started(Err(failed)) => failed.outcome(),
                    _ => continue,
                };
                self.pages.remove(&key);
                self.ended.push(Ended(key, outcome));
            }
        };
        // What else a page said is said again when the server is back.
        drop(tokio::time::timeout(lasts, heard).await);
    }

    /// End every page and wait until their browsers are gone.
    async fn close(&mut self, pages: &mut mpsc::UnboundedReceiver<(Key, Said)>) {
        for page in self.pages.values() {
            let _ = page.orders.send(Order::Stop(Stop::Ask { within_ms: 2000 }));
        }
        while !self.pages.is_empty() {
            self.overhear(pages, RETRY).await;
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.join("proof")
    }

    fn proof(&self) -> Option<Secret> {
        serde_json::from_slice(&std::fs::read(self.file()).ok()?).ok()
    }

    /// Whoever has it has every page. A half-written one must never be read.
    fn keep(&self, proof: &Secret) -> Result<(), String> {
        let new = self.folder.join("proof.new");
        let kept = || {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true).mode(0o600);
            let mut file = options.open(&new)?;
            file.write_all(&serde_json::to_vec(proof)?)?;
            file.sync_all()?;
            std::fs::rename(&new, self.file())
        };
        kept().map_err(|why| format!("the proof cannot be kept: {why}"))
    }

    const fn at(&self, key: Key) -> RunAt {
        RunAt {
            block: key.0,
            run: key.1,
            generation: self.generation,
        }
    }

    const fn report(&self, key: Key, report: Report) -> ToCore {
        let at = self.at(key);
        ToCore::Reported(Reported { at, report })
    }

    /// Take part until the connection ends or there is nothing left to do.
    async fn talk(
        &mut self,
        mut door: Door,
        ready: &Ready,
        pages: &mut mpsc::UnboundedReceiver<(Key, Said)>,
    ) -> Result<Over, NoDoor> {
        self.come_back(&mut door, ready);
        let mut idle = Instant::now();
        loop {
            if !self.pages.is_empty() {
                idle = Instant::now();
            }
            if door.is_free() {
                self.show(&mut door);
            }
            tokio::select! {
                heard = door.next() => match heard? {
                    Some(ToCreator::CreatorReplaced) => return Ok(Over::Replaced),
                    Some(heard) => self.hear(&mut door, heard),
                    None => {}
                },
                Some((key, said)) = pages.recv() => self.pass_on(&mut door, key, said),
                () = tokio::time::sleep_until((idle + IDLE).into()) => {
                    if self.pages.is_empty() && door.is_free() {
                        return Ok(Over::Idle);
                    }
                }
            }
        }
    }

    /// Say what is still here of what the server has on record.
    fn come_back(&mut self, door: &mut Door, ready: &Ready) {
        self.generation = ready.generation;
        self.asked.clear();
        self.turns.clear();
        for run in &ready.runs {
            let key = (run.block.block, run.run);
            let ended = self.ended.iter().position(|Ended(of, _)| *of == key);
            let open = matches!(
                run.state,
                RunState::Starting | RunState::Running | RunState::Stopping | RunState::Lost
            );
            if let Some(ended) = ended {
                let Ended(_, outcome) = self.ended.remove(ended);
                door.say(&self.resumed(key));
                door.say(&self.report(
                    key,
                    Report::BlockEnded {
                        outcome: outcome.into(),
                    },
                ));
            } else if let Some(page) = self.pages.get_mut(&key) {
                page.pictures.clear();
                let _ = page.orders.send(Order::Again);
                door.say(&self.resumed(key));
            } else if open && run.state != RunState::Starting {
                // It was here before this program was.
                door.say(&self.resumed(key));
                let outcome = Outcome::Unobserved.into();
                door.say(&self.report(key, Report::BlockEnded { outcome }));
            }
        }
        self.ended.clear();
        // Nobody can ever see one that the server does not know.
        let known = |key: &Key| {
            let mut runs = ready.runs.iter();
            runs.any(|run| (run.block.block, run.run) == *key)
        };
        for (_, page) in self.pages.iter().filter(|(key, _)| !known(key)) {
            let _ = page.orders.send(Order::Stop(Stop::Now));
        }
        let generation = self.generation;
        door.say(&ToCore::Said(FromCreator::ListDone { generation }));
    }

    const fn resumed(&self, key: Key) -> ToCore {
        let at = self.at(key);
        ToCore::Said(FromCreator::RunResumed { at, proc: None })
    }

    fn hear(&mut self, door: &mut Door, heard: ToCreator) {
        let of = |at: RunAt| (at.block, at.run);
        match heard {
            ToCreator::BlockStart { start, .. } => self.start(door, *start),
            ToCreator::BlockInput { at, input } => self.order(of(at), Order::Input(input)),
            ToCreator::BlockResize { at, size } => self.order(of(at), Order::Size(size)),
            ToCreator::BlockWatched {
                at,
                output,
                watched,
            } => {
                self.order(of(at), Order::Watched(output, watched));
            }
            ToCreator::BlockRead(asked) | ToCreator::BlockCall(asked) => {
                self.numbers += 1;
                self.asked.insert(self.numbers, asked.request);
                let page = asked.of.and_then(|at| self.pages.get(&of(at)));
                let order = Order::Call(self.numbers, Box::new(asked.call));
                if page.is_none_or(|page| page.orders.send(order).is_err()) {
                    let why = "that page is over".to_owned();
                    let gone = CallFailed::Refused { why };
                    self.answer(door, self.numbers, Err(gone));
                }
            }
            ToCreator::BlockStop { at, how } => self.stop(door, of(at), how),
            ToCreator::BlockClosed { at, gone } => self.stop(door, of(at), gone.how),
            ToCreator::RunAnswered { at, answer } => {
                if !matches!(answer, RunAnswer::Kept { .. }) {
                    // Nobody can ever see it again.
                    self.order(of(at), Order::Stop(Stop::Now));
                }
            }
            ToCreator::BlockReleased { block, run, .. } => {
                self.order((block, run), Order::Stop(Stop::Now));
            }
            ToCreator::ReviewStart { request, saved, .. } => {
                let review = Review {
                    options: saved,
                    summary: StartSummary::default(),
                    needs_owner: false,
                };
                let answer = Ok(review).into();
                door.say(&ToCore::Said(FromCreator::StartReview { request, answer }));
            }
            ToCreator::BlockSave { request, .. } => {
                // The address is kept whenever it changes.
                let answer = Ok(None).into();
                door.say(&ToCore::Said(FromCreator::BlockSaved { request, answer }));
            }
            ToCreator::Refused { what, why, .. } => tracing::warn!(what, why, "refused"),
            ToCreator::Unsupported { what } => tracing::warn!(what, "not supported"),
            _ => {}
        }
    }

    fn order(&self, key: Key, order: Order) {
        if let Some(page) = self.pages.get(&key) {
            // One that ends says so itself.
            let _ = page.orders.send(order);
        }
    }

    fn stop(&self, door: &mut Door, key: Key, how: Stop) {
        if self.pages.contains_key(&key) {
            self.order(key, Order::Stop(how));
        } else {
            let outcome = Outcome::Unobserved.into();
            door.say(&self.report(key, Report::BlockEnded { outcome }));
        }
    }

    fn start(&mut self, door: &mut Door, start: Start) {
        let key = (start.block.block, start.run);
        if self.pages.contains_key(&key) {
            // The server came back and does not know that it has begun.
            return self.started(door, key, Ok(()));
        }
        let (orders, told) = mpsc::unbounded_channel();
        let voice = Voice {
            key,
            to: self.said.clone(),
        };
        let place = Place {
            home: self.folder.join(format!("{}-{}", key.0, key.1.0)),
            browser: self.browser.clone(),
        };
        tokio::task::spawn_local(page::run(start, place, voice, orders.clone(), told));
        let pictures = BTreeMap::new();
        self.pages.insert(key, Held { orders, pictures });
    }

    fn started(&mut self, door: &mut Door, key: Key, started: Result<(), StartFailed>) {
        let at = self.at(key);
        door.say(&ToCore::Said(match started {
            Ok(()) => FromCreator::BlockStarted { at, proc: None },
            Err(failed) => {
                self.pages.remove(&key);
                FromCreator::BlockFailed { at, failed }
            }
        }));
    }

    fn pass_on(&mut self, door: &mut Door, key: Key, said: Said) {
        match said {
            Said::Started(started) => self.started(door, key, started),
            Said::Report(report) => door.say(&self.report(key, report)),
            Said::Picture(output, picture) => {
                if let Some(page) = self.pages.get_mut(&key) {
                    page.pictures.insert(output, picture);
                    if !self.turns.contains(&key) {
                        self.turns.push_back(key);
                    }
                }
            }
            Said::Answer(number, answer) => self.answer(door, number, answer),
            Said::Over(outcome) => {
                self.pages.remove(&key);
                let outcome = outcome.into();
                door.say(&self.report(key, Report::BlockEnded { outcome }));
            }
        }
    }

    fn answer(&mut self, door: &mut Door, number: u64, answer: Result<Opaque, CallFailed>) {
        if let Some(request) = self.asked.remove(&number) {
            let answer = answer.map(OpaqueText).into();
            door.say(&ToCore::Said(FromCreator::BlockResult { request, answer }));
        }
    }

    /// Give the next page's picture to the connection.
    fn show(&mut self, door: &mut Door) {
        while let Some(key) = self.turns.pop_front() {
            let Some(page) = self.pages.get_mut(&key) else {
                continue;
            };
            let Some((output, picture)) = page.pictures.pop_first() else {
                continue;
            };
            if !page.pictures.is_empty() {
                self.turns.push_back(key);
            }
            let _ = page.orders.send(Order::Taken(output.clone()));
            let item = Item::Snapshot(picture);
            door.say(&self.report(key, Report::BlockOutput { output, item }));
            return;
        }
    }
}
