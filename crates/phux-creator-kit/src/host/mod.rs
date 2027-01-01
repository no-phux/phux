//! A small host: core's side of the contract over an in-memory link.
//!
//! It keeps real [`Model`](phux_core::block::Model) rows and checks every change against the model's
//! rules, so a creator that would break one is caught here. It is a test
//! rig: it grants permission to everyone, undoes nothing and has no viewers
//! of its own. The server's own registry replaces it in every other place.

mod announce;
mod ask;
mod core;
mod live;
mod records;
mod register;
mod see;
mod take;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use phux_core::block::{
    BlockKey, CreatorGeneration, CreatorName, Opaque, Outcome, RunId, RunState,
};
use phux_core::{OperationId, ProcIdentity};
use phux_resource::creator::{
    Access, Contribution, Declaration, FromCreator, InputVerdict, Limits, MAX_BLOCKS,
    MAX_EVENT_BYTES, MAX_LINE_BYTES, MAX_OPEN_ASKS, MAX_RECORD_BYTES, MAX_SNAPSHOT_BYTES, Refused,
    RunAt, Secret, Start, Stop, ToCreator,
};
use tokio::sync::{Notify, mpsc, oneshot};

use crate::core::Restart;
use crate::link::Link;
pub use ask::owner;
use live::Live;
use records::Records;
pub use records::Stored;
use register::Lineage;

/// How long the host waits for a creator before it says it never answered.
pub const PATIENCE: Duration = Duration::from_secs(5);

/// Bytes a creator may send before it needs more credit.
const CREDIT: u64 = 16 * 1024 * 1024;

/// One connected creator.
struct Conn {
    /// The name it was installed under.
    name: CreatorName,
    send: mpsc::Sender<String>,
    /// Whether it is linked, so that its word on a process is the server's.
    linked: bool,
    declaration: Option<Declaration>,
    generation: Option<CreatorGeneration>,
    /// The registrations it follows from ([`Lineage`]).
    line: Option<usize>,
    /// Blocks it was refused because another registration held them.
    waiting_for: BTreeSet<BlockKey>,
    /// Runs it was told about when it registered.
    expected: Vec<(BlockKey, RunId)>,
    listed: bool,
    /// Bytes it may still send.
    credit: u64,
    /// Bytes taken and not given back yet. Many small ones are given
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
    /// Input that has to be judged: by which connection, and what it said.
    inputs: BTreeMap<OperationId, (u32, Option<InputVerdict>)>,
    /// Every line of registrations, and which one each belongs to. Stored: a
    /// proof outlives both sides.
    lines: Vec<Lineage>,
    lines_of: BTreeMap<(CreatorName, CreatorGeneration), usize>,
    /// The line each run began in. Stored: a run is given back to it.
    homes: BTreeMap<(BlockKey, RunId), usize>,
    /// Which connection was told of each stop that is still owed. The stops
    /// themselves are stored.
    told: BTreeMap<(BlockKey, RunId), u32>,
    /// Processes this host has seen itself.
    seen: Vec<ProcIdentity>,
    /// What plugins added to creators.
    contributions: Vec<(CreatorName, Contribution)>,
    /// How each run that is stopping was asked to.
    stops: BTreeMap<BlockKey, Stop>,
    /// What each run was started with.
    starts: BTreeMap<(BlockKey, RunId), Start>,
    /// What each block last asked to be kept.
    kept: BTreeMap<BlockKey, Opaque>,
    /// How each run that is over ended. Rows of ended blocks are gone.
    ended: BTreeMap<(BlockKey, RunId), Outcome>,
    /// Runs closed here whose creator may not have heard yet.
    closed: BTreeSet<(BlockKey, RunId)>,
    faults: Vec<String>,
    notes: Vec<String>,
    window: u64,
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
                inputs: BTreeMap::new(),
                lines: Vec::new(),
                lines_of: BTreeMap::new(),
                homes: BTreeMap::new(),
                told: BTreeMap::new(),
                seen: Vec::new(),
                contributions: Vec::new(),
                stops: BTreeMap::new(),
                starts: BTreeMap::new(),
                kept: BTreeMap::new(),
                ended: BTreeMap::new(),
                closed: BTreeSet::new(),
                faults: Vec::new(),
                notes: Vec::new(),
                window: CREDIT,
            }),
            changed: Notify::new(),
        }))
    }

    /// A new host that gives creators this much credit.
    #[must_use]
    pub fn with_credit(window: u64) -> Self {
        let host = Self::new();
        host.with(|state| state.window = window);
        host
    }

    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        let result = f(&mut self.0.state.borrow_mut());
        self.0.changed.notify_waiters();
        result
    }

    fn see<R>(&self, f: impl FnOnce(&State) -> R) -> R {
        f(&self.0.state.borrow())
    }

    /// Connect a creator installed under `name`, a program of its own.
    #[must_use]
    pub fn connect(&self, name: &CreatorName, link: Link) -> Connected {
        self.connect_as(name, link, false)
    }

    /// Connect a creator that is linked into this host.
    #[must_use]
    pub fn connect_linked(&self, name: &CreatorName, link: Link) -> Connected {
        self.connect_as(name, link, true)
    }

    fn connect_as(&self, name: &CreatorName, link: Link, linked: bool) -> Connected {
        let Link { send, mut recv } = link;
        let id = self.with(|state| {
            let id = state.fresh_id();
            let conn = Conn {
                name: name.clone(),
                send,
                linked,
                declaration: None,
                generation: None,
                line: None,
                waiting_for: BTreeSet::new(),
                expected: Vec::new(),
                listed: false,
                credit: state.window,
                owed: 0,
            };
            state.conns.insert(id, conn);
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

    /// Let a plugin add a flavor to a creator that is registered.
    ///
    /// # Errors
    ///
    /// Why the creator can't take it.
    pub fn contribute(&self, creator: &CreatorName, added: Contribution) -> Result<(), Refused> {
        let declaration = self.declaration(creator);
        let declaration = declaration.ok_or_else(|| Refused::new("it is not registered"))?;
        declaration.base_of(&added)?;
        self.with(|state| state.contributions.push((creator.clone(), added)));
        Ok(())
    }

    /// Whether whoever is on this connection has given its whole list.
    #[must_use]
    pub fn has_listed(&self, connected: &Connected) -> bool {
        self.see(|state| {
            let conn = state.conns.get(&connected.id);
            conn.is_some_and(|conn| conn.listed)
        })
    }

    /// Whether a connection is still up.
    #[must_use]
    pub fn is_connected(&self, connected: &Connected) -> bool {
        self.see(|state| state.conns.contains_key(&connected.id))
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

    /// Give back what was taken in, once it is worth a message.
    fn give_back(&mut self, id: u32, bytes: u64) {
        let worth = self.window / 4;
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        conn.owed += bytes;
        if conn.owed > 0 && (conn.owed >= worth || conn.credit < worth) {
            let bytes = std::mem::take(&mut conn.owed);
            conn.credit += bytes;
            self.say(id, &ToCreator::Credit { bytes });
        }
    }

    /// A run's own way in, for one try at starting it.
    fn access_for(&mut self, block: BlockKey) -> Access {
        Access {
            socket: format!("/run/phux/{block}.sock").into(),
            token: Some(self.secret()),
        }
    }

    /// Note the line a run begins in.
    fn begins(&mut self, block: BlockKey, run: RunId, generation: CreatorGeneration) {
        let creator = self.records.model().block(block);
        let creator = creator.map(|block| block.made_by.creator.clone());
        let line = creator.and_then(|creator| self.lines_of.get(&(creator, generation)));
        if let Some(line) = line.copied() {
            self.homes.insert((block, run), line);
        }
    }

    fn secret(&mut self) -> Secret {
        let mut bytes = [0; 32];
        bytes[..16].copy_from_slice(&self.records.fresh());
        bytes[16..].copy_from_slice(&self.records.fresh());
        Secret::from_bytes(bytes)
    }

    /// A connection is gone. Its blocks stay as they are; whoever waits for
    /// an answer learns that there is none.
    fn gone(&mut self, id: u32) {
        let held: Vec<_> = self
            .records
            .model()
            .blocks()
            .map(|block| block.key)
            .filter(|key| self.owner(*key).is_some_and(|(owner, _)| owner == id))
            .collect();
        self.drop_conn(id);
        for key in held {
            self.release(key);
        }
    }

    fn drop_conn(&mut self, id: u32) {
        if self.conns.remove(&id).is_some() {
            // Dropping a waiter is how it learns.
            self.waits.retain(|_, (conn, _)| *conn != id);
        }
        self.told.retain(|_, told| *told != id);
    }

    fn limits(&self) -> Limits {
        let at_most = |bytes: usize| self.window.min(bytes as u64);
        Limits {
            line: at_most(MAX_LINE_BYTES),
            record: at_most(MAX_RECORD_BYTES),
            snapshot: at_most(MAX_SNAPSHOT_BYTES),
            event: at_most(MAX_EVENT_BYTES),
            asks: MAX_OPEN_ASKS as u64,
            blocks: MAX_BLOCKS as u64,
            credit: self.window,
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
