//! A small host: core's side of the contract over an in-memory link.
//!
//! It keeps real [`Model`] rows and checks every change against the model's
//! rules, so a creator that would break one is caught here. It is a test
//! rig: it grants permission to everyone, undoes nothing and has no viewers
//! of its own. The server's own registry replaces it in every other place.

mod ask;
mod live;
mod records;
mod register;
mod take;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use phux_core::OperationId;
use phux_core::block::{
    Block, BlockKey, CreatorGeneration, CreatorName, Model, Opaque, Outcome, Run, RunId, RunState,
};
use phux_resource::creator::{
    Ask, Cut, Declaration, FromCreator, Limits, LogRecord, MAX_LINE_BYTES, MAX_RECORD_BYTES,
    MAX_SNAPSHOT_BYTES, Refused, RunAt, SnapshotValue, Start, Status, Tag, ToCreator,
};
use tokio::sync::{Notify, mpsc, oneshot};

use crate::link::Link;
pub use ask::{Use, owner};
use live::Live;
use records::Records;
pub use records::Stored;

/// How long the host waits for a creator before it says it never answered.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// Bytes of output a creator may send before it needs more credit.
const OUTPUT_CREDIT: u64 = 8 * 1024 * 1024;

/// One connected creator.
struct Conn {
    /// The name it was installed under.
    name: CreatorName,
    send: mpsc::Sender<String>,
    declaration: Option<Declaration>,
    generation: Option<CreatorGeneration>,
    /// Runs it was told about when it registered.
    expected: Vec<(BlockKey, RunId)>,
    listed: bool,
    /// Output bytes it may still send.
    credit: u64,
    /// Output bytes taken and not given back yet. Many small ones are given
    /// back as one: a message for each would fill the creator's queue.
    owed: u64,
}

/// What an answer is an answer to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Wait {
    Request(u32),
    Start(BlockKey, RunId),
    Answer(OperationId),
}

struct State {
    records: Records,
    conns: BTreeMap<u32, Conn>,
    next: u32,
    live: BTreeMap<BlockKey, Live>,
    waits: BTreeMap<Wait, (u32, oneshot::Sender<FromCreator>)>,
    /// What each run was started with.
    starts: BTreeMap<(BlockKey, RunId), Start>,
    /// What each block last asked to be kept.
    kept: BTreeMap<BlockKey, Opaque>,
    /// How each run that is over ended. Rows of ended blocks are gone.
    ended: BTreeMap<(BlockKey, RunId), Outcome>,
    /// Runs closed here whose creator may not have heard yet.
    closed: BTreeSet<(BlockKey, RunId)>,
    /// Things said about them since.
    late: usize,
    faults: Vec<String>,
    notes: Vec<String>,
    /// Types of messages creators said they don't know.
    unknown: Vec<String>,
    gives_credit: bool,
    output_credit: u64,
}

struct Inner {
    state: RefCell<State>,
    changed: Notify,
}

/// The host. Clones are the same one. It runs inside a [`LocalSet`].
///
/// [`LocalSet`]: tokio::task::LocalSet
#[derive(Clone)]
pub struct Host(Rc<Inner>);

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").finish_non_exhaustive()
    }
}

/// What a new server process finds when it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restart {
    /// It took over from the old one: outputs were handed over.
    Upgrade,
    /// It has only what was stored.
    Cold,
}

/// A connection the test may cut.
#[derive(Debug)]
pub struct Connected {
    id: u32,
    reader: tokio::task::JoinHandle<()>,
}

impl Default for Host {
    fn default() -> Self {
        Self::new()
    }
}

impl Host {
    /// A new host with nothing on it.
    #[must_use]
    pub fn new() -> Self {
        Self(Rc::new(Inner {
            state: RefCell::new(State {
                records: Records::new(),
                conns: BTreeMap::new(),
                next: 1,
                live: BTreeMap::new(),
                waits: BTreeMap::new(),
                starts: BTreeMap::new(),
                kept: BTreeMap::new(),
                ended: BTreeMap::new(),
                closed: BTreeSet::new(),
                late: 0,
                faults: Vec::new(),
                notes: Vec::new(),
                unknown: Vec::new(),
                gives_credit: true,
                output_credit: OUTPUT_CREDIT,
            }),
            changed: Notify::new(),
        }))
    }

    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        let result = f(&mut self.0.state.borrow_mut());
        self.0.changed.notify_waiters();
        result
    }

    fn see<R>(&self, f: impl FnOnce(&State) -> R) -> R {
        f(&self.0.state.borrow())
    }

    /// Connect a creator installed under `name`.
    #[must_use]
    pub fn connect(&self, name: &CreatorName, link: Link) -> Connected {
        let Link { send, mut recv } = link;
        let id = self.with(|state| {
            let id = state.fresh_id();
            state.conns.insert(
                id,
                Conn {
                    name: name.clone(),
                    send,
                    declaration: None,
                    generation: None,
                    expected: Vec::new(),
                    listed: false,
                    credit: state.output_credit,
                    owed: 0,
                },
            );
            id
        });
        let host = self.clone();
        let reader = tokio::task::spawn_local(async move {
            while let Some(line) = recv.recv().await {
                host.with(|state| state.hear(id, &line));
            }
            host.with(|state| state.gone(id));
        });
        Connected { id, reader }
    }

    /// Cut a connection from this side. The creator is not told why.
    pub fn cut(&self, connected: &Connected) {
        connected.reader.abort();
        self.with(|state| state.gone(connected.id));
    }

    /// Replace the server process. Every connection is lost. `change` may
    /// edit what was stored, as a newer build would have.
    ///
    /// # Errors
    ///
    /// [`Refused`] when what is stored breaks a rule or can't be read.
    pub fn restart(&self, how: Restart, change: impl FnOnce(&mut Stored)) -> Result<(), Refused> {
        self.with(|state| {
            let ids: Vec<_> = state.conns.keys().copied().collect();
            for id in ids {
                state.gone(id);
            }
            let mut stored = state.records.store()?;
            change(&mut stored);
            state.records.load(&stored)?;
            if how == Restart::Cold {
                state.live.clear();
            }
            Ok(())
        })
    }

    /// Everything stored, as text.
    ///
    /// # Errors
    ///
    /// [`Refused`] when a row can't be written.
    pub fn stored(&self) -> Result<Stored, Refused> {
        self.see(|state| state.records.store())
    }

    /// Wait until `ready` gives a value.
    ///
    /// # Errors
    ///
    /// `what` never happened within [`PATIENCE`].
    pub async fn until<T>(
        &self,
        what: &str,
        ready: impl Fn(&Self) -> Option<T>,
    ) -> Result<T, String> {
        let wait = async {
            loop {
                let changed = self.0.changed.notified();
                if let Some(value) = ready(self) {
                    return value;
                }
                changed.await;
            }
        };
        let found = tokio::time::timeout(PATIENCE, wait).await;
        found.map_err(|_| format!("never happened: {what}"))
    }

    /// Let everything already on its way arrive.
    pub async fn settle(&self) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    /// Everything a creator said that it may not say.
    #[must_use]
    pub fn faults(&self) -> Vec<String> {
        self.see(|state| state.faults.clone())
    }

    /// Fields creators sent that this build does not know.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        self.see(|state| state.notes.clone())
    }

    /// Messages creators said they do not know.
    #[must_use]
    pub fn unknown(&self) -> Vec<String> {
        self.see(|state| state.unknown.clone())
    }

    /// How often something was said about a run that was closed here.
    #[must_use]
    pub fn late(&self) -> usize {
        self.see(|state| state.late)
    }

    /// What a creator declared, once it is registered.
    #[must_use]
    pub fn declaration(&self, creator: &CreatorName) -> Option<Declaration> {
        self.see(|state| state.registered(creator)?.declaration.clone())
    }

    /// A creator's registration, while it is connected.
    #[must_use]
    pub fn generation(&self, creator: &CreatorName) -> Option<CreatorGeneration> {
        self.see(|state| state.registered(creator)?.generation)
    }

    /// Whether a creator has given its whole list since it registered.
    #[must_use]
    pub fn listed(&self, creator: &CreatorName) -> bool {
        self.see(|state| state.registered(creator).is_some_and(|conn| conn.listed))
    }

    /// Everything stored about blocks.
    #[must_use]
    pub fn model(&self) -> Model {
        self.see(|state| state.records.model().clone())
    }

    /// One block's row.
    #[must_use]
    pub fn block(&self, key: BlockKey) -> Option<Block> {
        self.see(|state| state.records.model().block(key).cloned())
    }

    /// One block's current run.
    #[must_use]
    pub fn run(&self, key: BlockKey) -> Option<Run> {
        self.see(|state| state.records.run(key).cloned())
    }

    /// How a run ended, also after its block is gone.
    #[must_use]
    pub fn ended(&self, key: BlockKey, run: RunId) -> Option<Outcome> {
        self.see(|state| state.ended.get(&(key, run)).cloned())
    }

    /// Every block of a creator, by key.
    #[must_use]
    pub fn blocks_of(&self, creator: &CreatorName) -> Vec<Block> {
        self.see(|state| {
            let blocks = state.records.model().blocks();
            blocks
                .filter(|block| block.made_by.creator == *creator)
                .cloned()
                .collect()
        })
    }

    /// Whether a creator is connected and registered.
    #[must_use]
    pub fn is_up(&self, creator: &CreatorName) -> bool {
        self.see(|state| state.registered(creator).is_some())
    }

    /// The last state a block reported.
    #[must_use]
    pub fn status(&self, key: BlockKey) -> Status {
        self.live(key, |live| live.status.clone())
    }

    /// The questions a block is asking.
    #[must_use]
    pub fn asks(&self, key: BlockKey) -> Vec<Ask> {
        self.live(key, |live| live.asks.values().cloned().collect())
    }

    /// The records of one of a block's logs.
    #[must_use]
    pub fn log(&self, key: BlockKey, output: &str) -> Vec<LogRecord> {
        self.live(key, |live| {
            let log = live.logs.iter().find(|(name, _)| **name == *output);
            log.map_or_default(|(_, log)| log.records.clone())
        })
    }

    /// The newest value of one of a block's snapshots.
    #[must_use]
    pub fn snapshot(&self, key: BlockKey, output: &str) -> Option<SnapshotValue> {
        self.live(key, |live| {
            let mut all = live.snapshots.iter();
            all.find(|(name, _)| **name == *output)
                .map(|(_, value)| value.clone())
        })
    }

    /// The number of a stream's last chunk, and every byte since it began.
    #[must_use]
    pub fn stream(&self, key: BlockKey, output: &str) -> (u64, Vec<u8>) {
        self.live(key, |live| {
            let stream = live.streams.iter().find(|(name, _)| **name == *output);
            stream.map_or_default(|(_, stream)| (stream.seq, stream.bytes.clone()))
        })
    }

    /// The pictures a stream started over from.
    #[must_use]
    pub fn cuts(&self, key: BlockKey, output: &str) -> Vec<Cut> {
        self.live(key, |live| {
            let stream = live.streams.iter().find(|(name, _)| **name == *output);
            stream.map_or_default(|(_, stream)| stream.cuts.clone())
        })
    }

    /// What a block last asked to be kept for a later run.
    #[must_use]
    pub fn kept(&self, key: BlockKey) -> Option<Opaque> {
        self.see(|state| state.kept.get(&key).cloned())
    }

    /// The names of the events a block announced.
    #[must_use]
    pub fn events(&self, key: BlockKey) -> Vec<Tag> {
        self.live(key, |live| {
            live.events.iter().map(|(name, _)| name.clone()).collect()
        })
    }

    fn live<R: Default>(&self, key: BlockKey, f: impl FnOnce(&Live) -> R) -> R {
        self.see(|state| state.live.get(&key).map_or_default(f))
    }

    /// Stop giving credit back, and give this much to creators that connect
    /// from now on.
    pub fn hold_credit(&self, credit: u64) {
        self.with(|state| {
            state.gives_credit = false;
            state.output_credit = credit;
        });
    }

    /// Give a connected creator more credit, and go on giving it back.
    pub fn give_credit(&self, creator: &CreatorName, bytes: u64) {
        self.with(|state| {
            state.gives_credit = true;
            let id = state.conn_of(creator);
            if let Some(id) = id {
                state.credit(id, bytes);
            }
        });
    }

    /// Send a line as it is, such as one from a newer host.
    pub fn send_raw(&self, creator: &CreatorName, line: String) {
        self.with(|state| {
            let conn = state.registered(creator);
            if conn.is_none_or(|conn| conn.send.try_send(line).is_err()) {
                state.faults.push(format!("{creator} is not reading"));
            }
        });
    }
}

impl State {
    const fn fresh_id(&mut self) -> u32 {
        let id = self.next;
        self.next += 1;
        id
    }

    fn conn_of(&self, creator: &CreatorName) -> Option<u32> {
        let mut conns = self.conns.iter().rev();
        conns
            .find(|(_, conn)| conn.name == *creator && conn.generation.is_some())
            .map(|(id, _)| *id)
    }

    fn registered(&self, creator: &CreatorName) -> Option<&Conn> {
        self.conns.get(&self.conn_of(creator)?)
    }

    /// The live connection that owns a run, and how it names it.
    fn owner(&self, key: BlockKey) -> Option<(u32, RunAt)> {
        let run = self.records.run(key)?;
        let at = RunAt {
            block: key,
            run: run.id,
            generation: run.generation,
        };
        let creator = &self.records.model().block(key)?.made_by.creator;
        let mut conns = self.conns.iter();
        let (id, _) = conns
            .find(|(_, conn)| conn.name == *creator && conn.generation == Some(run.generation))?;
        Some((*id, at))
    }

    /// Queue a message. A creator that does not read is cut off.
    fn say(&mut self, id: u32, message: &ToCreator) {
        let Some(conn) = self.conns.get(&id) else {
            return;
        };
        let sent = message.to_line().map(|line| conn.send.try_send(line));
        match sent {
            Ok(Ok(())) => {}
            Ok(Err(mpsc::error::TrySendError::Closed(_))) => self.gone(id),
            Ok(Err(mpsc::error::TrySendError::Full(_))) => {
                self.faults.push(format!("{} stopped reading", conn.name));
                self.gone(id);
            }
            Err(error) => self.faults.push(format!("the host could not say: {error}")),
        }
    }

    /// Give back what was taken, once it is worth a message.
    fn give_back(&mut self, id: u32, bytes: u64) {
        let worth = self.output_credit / 4;
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        conn.owed += bytes;
        if self.gives_credit && conn.owed >= worth {
            let owed = std::mem::take(&mut conn.owed);
            self.credit(id, owed);
        }
    }

    fn credit(&mut self, id: u32, bytes: u64) {
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.credit = conn.credit.saturating_add(bytes);
            self.say(id, &ToCreator::Credit { bytes });
        }
    }

    /// A connection is gone. Its blocks stay as they are; whoever waits for
    /// an answer learns that there is none.
    fn gone(&mut self, id: u32) {
        if self.conns.remove(&id).is_some() {
            // Dropping a waiter is how it learns.
            self.waits.retain(|_, (conn, _)| *conn != id);
        }
    }

    const fn limits(&self) -> Limits {
        Limits {
            line: MAX_LINE_BYTES as u64,
            record: MAX_RECORD_BYTES as u64,
            snapshot: MAX_SNAPSHOT_BYTES as u64,
            output: self.output_credit,
        }
    }
}

/// Whether a run may still be spoken about.
const fn is_open(state: RunState) -> bool {
    matches!(
        state,
        RunState::Starting | RunState::Running | RunState::Stopping
    )
}
