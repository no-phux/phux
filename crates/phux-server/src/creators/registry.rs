//! What the registry holds, and who is connected.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::path::PathBuf;

use phux_core::block::{
    Block, BlockKey, BlockRef, Caller, CreatorGeneration, CreatorName, Effect, ExternalId, Model,
    Refusal, RunId, RunState,
};
use phux_core::{Actor, FreshKeys, InstanceId, Stamp};
use phux_resource::creator::{Declaration, Refused, RunAt, Stop, ToCore, ToCreator};

use super::ask::Waits;
use super::conn::Credit;
use super::live::{Live, why};
use super::pace::Pace;
use super::port::Linked;
use super::said::Said;
use super::sending::Unsent;
use super::{Around, Homes, Keep, News, Opening, Peer, ProofHash};

/// Names one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConnId(pub u64);

/// Why something was not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// Core refused it. Nothing changed.
    Refused(Refusal),
    /// The registry refused it. Nothing changed.
    Not(String),
    /// It could not be stored. Nothing changed, and it may work later.
    Store(String),
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refusal) => refusal.fmt(f),
            Self::Not(why) | Self::Store(why) => f.write_str(why),
        }
    }
}

impl From<Refused> for Failed {
    fn from(refused: Refused) -> Self {
        Self::Not(refused.why)
    }
}

/// One connected creator.
#[derive(Debug)]
pub(super) struct Conn {
    /// The name it was installed under.
    pub(super) name: CreatorName,
    pub(super) peer: Box<dyn Peer>,
    /// What it may still send. A linked creator has none to count.
    pub(super) credit: Option<Credit>,
    pub(super) registered: Option<Registration>,
    /// What it said that is not taken yet, and what each message cost.
    pub(super) inbox: VecDeque<(ToCore, u64)>,
    /// Lines that were no message.
    pub(super) bad_lines: u32,
    /// How many events it has told ([`super::Registry::events_of`]).
    pub(super) events: u64,
    /// What it says, when it is built into the server.
    pub(super) said: Option<Said>,
    /// What piled up for it and is not sent yet.
    pub(super) unsent: Unsent,
    /// The block that its program runs in ([`super::Registry::runs_in`]).
    pub(super) runs_in: Option<BlockKey>,
}

/// A connection's registration.
#[derive(Debug)]
pub(super) struct Registration {
    pub(super) generation: CreatorGeneration,
    pub(super) declaration: Declaration,
    /// The hash of its proof, which is the same for all it follows from.
    pub(super) line: ProofHash,
    /// Whether it has said its whole list. Until then it may not have saved
    /// its proof, so nothing is started there. A linked creator has no file to
    /// save one in, and never loses a message.
    pub(super) listed: bool,
    /// Runs of its own line it was told of and has not taken back.
    pub(super) expected: BTreeSet<(BlockKey, RunId)>,
    /// Blocks it was refused because another registration held them.
    pub(super) waiting: BTreeMap<BlockKey, (RunId, Option<ExternalId>)>,
    /// Runs it was told are closed. What it still says of them crossed that.
    pub(super) closed: BTreeSet<(BlockKey, RunId)>,
    /// Runs that were over before it registered, and that it still shows.
    pub(super) shows: BTreeMap<BlockKey, RunId>,
}

/// The registry. See the [module](super).
#[derive(Debug)]
pub struct Registry<K, A> {
    pub(super) model: Model,
    pub(super) keep: K,
    pub(super) around: A,
    pub(super) server: InstanceId,
    pub(super) keys: Keys,
    pub(super) conns: BTreeMap<ConnId, Conn>,
    next: u64,
    /// Names programs may never take, even while a linked creator is away.
    linked_names: BTreeSet<CreatorName>,
    /// Registrations that may speak.
    pub(super) up: Up,
    /// Those of them something may be started on.
    pub(super) ready: Up,
    /// Who has a claim on each run. Stored: it is given back to them.
    pub(super) homes: Homes,
    /// How often each creator made it write. By name, so that coming back
    /// earns nobody another burst.
    pub(super) paces: BTreeMap<CreatorName, Pace>,
    /// How often it wrote.
    pub(super) writes: u64,
    pub(super) live: BTreeMap<BlockKey, Live>,
    pub(super) waits: Waits,
    /// Which connection was told of each stop that is still owed. The stops
    /// themselves are stored.
    pub(super) told: BTreeMap<(BlockKey, RunId), ConnId>,
    /// How to show runs that are about to start.
    pub(super) openings: BTreeMap<BlockKey, Opening>,
    /// Blocks whose creator declares facts they do not fit yet.
    pub(super) unfit: BTreeSet<BlockKey>,
    /// Bytes each block has saved.
    pub(super) saved: BTreeMap<BlockKey, u64>,
    /// The block an answer is being made about.
    pub(super) answering: Option<BlockKey>,
    /// Stops that wait for that answer, or for the start before them.
    pub(super) late_stops: BTreeMap<BlockKey, Effect>,
    /// Runs that end because the server does.
    pub(super) leaves: BTreeSet<(BlockKey, RunId)>,
    /// Where programs reach the ssh keys that clients lend, if they may.
    pub(super) ssh_agent: Option<PathBuf>,
    /// How many ids of its own each creator has used.
    pub(super) ids: BTreeMap<CreatorName, usize>,
}

/// Registrations by creator.
pub(super) type Up = BTreeMap<CreatorName, BTreeSet<CreatorGeneration>>;

/// Fresh keys, whoever makes them.
pub(super) struct Keys(Box<dyn FreshKeys>);

impl Keys {
    pub(super) fn source(&mut self) -> &mut dyn FreshKeys {
        &mut *self.0
    }

    pub(super) fn fresh(&mut self) -> [u8; 16] {
        self.0.fresh()
    }

    /// 32 bytes nobody can guess, if whoever makes the keys is random.
    pub(super) fn secret(&mut self) -> [u8; 32] {
        let mut secret = [0; 32];
        secret[..16].copy_from_slice(&self.fresh());
        secret[16..].copy_from_slice(&self.fresh());
        secret
    }
}

impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Keys")
    }
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// Take over the records of this host. `keys` must be random: proofs come
    /// from it too.
    ///
    /// # Errors
    ///
    /// [`Failed::Store`] when what is stored can't be read.
    pub fn new(
        model: Model,
        keep: K,
        mut around: A,
        server: InstanceId,
        keys: Box<dyn FreshKeys>,
    ) -> Result<Self, Failed> {
        let saved = keep.saved_bytes().map_err(|error| store(&error))?;
        let homes = keep.homes().map_err(|error| store(&error))?;
        let mut ids: BTreeMap<CreatorName, usize> = BTreeMap::new();
        for external in model.clone().into_rows().externals {
            *ids.entry(external.creator).or_default() += 1;
        }
        // All else that a block says, its creator says again.
        for block in model.blocks().filter(|block| why(block).is_some()) {
            around.news(News::Live(block.key));
        }
        Ok(Self {
            model,
            keep,
            around,
            server,
            keys: Keys(keys),
            conns: BTreeMap::new(),
            next: 1,
            linked_names: BTreeSet::new(),
            up: Up::new(),
            ready: Up::new(),
            homes,
            paces: BTreeMap::new(),
            writes: 0,
            live: BTreeMap::new(),
            waits: Waits::default(),
            told: BTreeMap::new(),
            openings: BTreeMap::new(),
            unfit: BTreeSet::new(),
            saved,
            answering: None,
            late_stops: BTreeMap::new(),
            leaves: BTreeSet::new(),
            ssh_agent: None,
            ids,
        })
    }

    /// What a flavor that uses it is started with from now on: the socket of
    /// the ssh keys that clients lend.
    pub fn set_ssh_agent(&mut self, socket: Option<PathBuf>) {
        self.ssh_agent = socket;
    }

    /// The records.
    #[must_use]
    pub const fn model(&self) -> &Model {
        &self.model
    }

    /// Forget old answers, as the store does when it opens
    /// ([`Model::prune_receipts`]). Call it now and then.
    pub fn prune_receipts(&mut self, before: Stamp, keep_at_most: usize, young: Stamp) {
        self.model.prune_receipts(before, keep_at_most, young);
    }

    /// Where it stores things.
    pub const fn stored(&self) -> &K {
        &self.keep
    }

    /// Where it stores things.
    pub const fn keep_mut(&mut self) -> &mut K {
        &mut self.keep
    }

    /// The rest of the server.
    #[must_use]
    pub const fn around(&self) -> &A {
        &self.around
    }

    /// The rest of the server.
    pub const fn around_mut(&mut self) -> &mut A {
        &mut self.around
    }

    /// Stop, and give back what it was made with. Every connection is gone.
    #[must_use]
    pub fn into_parts(self) -> (Model, K, A) {
        (self.model, self.keep, self.around)
    }

    /// Take a connection of the creator installed under `name`, a program of
    /// its own. The caller has checked that name: this only compares it with
    /// what the creator declares.
    pub fn connect(&mut self, name: &CreatorName, peer: Box<dyn Peer>) -> ConnId {
        self.add(name, peer, Some(Credit::full()))
    }

    /// Take a creator that is linked into the server. It has no credit: its
    /// own queue is bounded ([`super::Linked`]), and its word on a process is
    /// the server's.
    pub fn connect_linked(&mut self, name: &CreatorName, peer: Box<dyn Peer>) -> ConnId {
        self.linked_names.insert(name.clone());
        self.add(name, peer, None)
    }

    /// Whether this name belongs to a creator linked into the server.
    #[must_use]
    pub fn is_linked_name(&self, name: &CreatorName) -> bool {
        self.linked_names.contains(name)
    }

    /// Whether a program of this name is connected already.
    #[must_use]
    pub fn has_program(&self, name: &CreatorName) -> bool {
        self.conns
            .values()
            .any(|conn| conn.credit.is_some() && conn.name == *name)
    }

    /// Take a creator that is built into the server ([`Linked::new`]). Call
    /// [`Self::listen`] each time [`Said::more`] says so.
    pub fn connect_built_in(&mut self, name: &CreatorName, linked: Linked, said: Said) -> ConnId {
        let id = self.connect_linked(name, Box::new(linked));
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.said = Some(said);
        }
        id
    }

    fn add(&mut self, name: &CreatorName, peer: Box<dyn Peer>, credit: Option<Credit>) -> ConnId {
        let id = ConnId(self.next);
        self.next += 1;
        let conn = Conn {
            name: name.clone(),
            peer,
            credit,
            registered: None,
            inbox: VecDeque::new(),
            bad_lines: 0,
            events: 0,
            said: None,
            unsent: Unsent::default(),
            runs_in: None,
        };
        self.conns.insert(id, conn);
        id
    }

    /// Whether a connection is still up.
    #[must_use]
    pub fn is_connected(&self, id: ConnId) -> bool {
        self.conns.contains_key(&id)
    }

    pub(super) fn registration(&self, id: ConnId) -> Option<&Registration> {
        self.conns.get(&id)?.registered.as_ref()
    }

    pub(super) fn registration_mut(&mut self, id: ConnId) -> Option<&mut Registration> {
        self.conns.get_mut(&id)?.registered.as_mut()
    }

    /// Whether a creator is there and can start things.
    #[must_use]
    pub fn is_ready(&self, creator: &CreatorName) -> bool {
        self.ready.get(creator).is_some_and(|up| !up.is_empty())
    }

    /// Whether a creator is there, even if it has not said its whole list yet.
    #[must_use]
    pub fn is_up(&self, creator: &CreatorName) -> bool {
        self.up.contains_key(creator)
    }

    /// The newest registration of a creator that starts things.
    pub(super) fn newest(&self, creator: &CreatorName) -> Option<(ConnId, &Registration)> {
        newest_of(&self.conns, creator)
    }

    /// The live connection that holds a block's run, or shows what is left
    /// of it, and how it names it.
    pub(super) fn owner(&self, key: BlockKey) -> Option<(ConnId, RunAt)> {
        let block = self.model.block(key)?;
        let run = block.run.as_ref()?;
        let holds = self.conn_of(&block.made_by.creator, run.generation);
        let holds = holds.map(|id| (id, run.generation));
        let (id, generation) = holds.or_else(|| self.shown_by(key, run.id))?;
        let at = RunAt {
            block: key,
            run: run.id,
            generation,
        };
        Some((id, at))
    }

    fn shown_by(&self, block: BlockKey, run: RunId) -> Option<(ConnId, CreatorGeneration)> {
        self.conns.iter().find_map(|(id, conn)| {
            let at = conn.registered.as_ref()?;
            (at.shows.get(&block) == Some(&run)).then_some((*id, at.generation))
        })
    }

    pub(super) fn conn_of(
        &self,
        creator: &CreatorName,
        generation: CreatorGeneration,
    ) -> Option<ConnId> {
        let mut conns = self.conns.iter();
        let is_it = |at: &Registration| at.generation == generation;
        let found = conns
            .find(|(_, conn)| conn.name == *creator && conn.registered.as_ref().is_some_and(is_it));
        found.map(|(id, _)| *id)
    }

    pub(super) const fn here(&self, block: BlockKey) -> BlockRef {
        BlockRef {
            host: self.model.host(),
            block,
        }
    }

    /// Queue a message. A creator that does not read is given up.
    pub(super) fn say(&mut self, id: ConnId, message: ToCreator) {
        let said = self.conns.get(&id).map(|conn| conn.peer.say(message));
        if said.is_some_and(|said| said.is_err()) {
            self.drop_conn(id, "it does not read what it is sent");
        }
    }

    /// Say something to whoever holds a block's run. Whether anyone does.
    pub(super) fn tell(&mut self, key: BlockKey, message: impl FnOnce(RunAt) -> ToCreator) -> bool {
        let owner = self.owner(key).filter(|_| !self.is_unasked(key));
        let Some((id, at)) = owner else {
            return false;
        };
        self.say(id, message(at));
        true
    }

    /// A connection is gone. Its blocks stay as they are, and whoever waits
    /// for an answer from it learns that there is none.
    pub fn disconnected(&mut self, id: ConnId) {
        self.drop_conn(id, "its connection ended");
    }

    pub(super) fn drop_conn(&mut self, id: ConnId, why: &str) {
        let Some(conn) = self.conns.remove(&id) else {
            return;
        };
        self.waits.drop_of(id);
        self.told.retain(|_, told| *told != id);
        let generation = conn.registered.as_ref().map(|at| at.generation);
        for up in [&mut self.up, &mut self.ready] {
            let left = up.get_mut(&conn.name);
            if let (Some(left), Some(generation)) = (left, generation) {
                left.remove(&generation);
            }
            up.retain(|_, left| !left.is_empty());
        }
        self.around.news(News::Down {
            creator: conn.name,
            generation,
            why: why.to_owned(),
        });
        self.tell_released();
    }

    pub(super) fn is_pending(&self, block: BlockKey, run: RunId) -> bool {
        let mut stops = self.model.stops();
        stops.any(|stop| (stop.block, stop.run.id) == (block, run))
    }
}

/// [`Registry::newest`], for who can't lend the whole registry.
pub(super) fn newest_of<'a>(
    conns: &'a BTreeMap<ConnId, Conn>,
    creator: &CreatorName,
) -> Option<(ConnId, &'a Registration)> {
    let conns = conns.iter().filter(|(_, conn)| conn.name == *creator);
    let up = conns.filter_map(|(id, conn)| Some((*id, conn.registered.as_ref()?)));
    up.filter(|(_, at)| at.listed)
        .max_by_key(|(_, at)| at.generation)
}

pub(super) fn store(error: &impl fmt::Display) -> Failed {
    Failed::Store(error.to_string())
}

/// How long a creator has to stop something by itself.
const GRACE_MS: u32 = 1_000;

pub(super) const fn how(force: bool) -> Stop {
    if force {
        Stop::Now
    } else {
        Stop::Ask {
            within_ms: GRACE_MS,
        }
    }
}

/// The creator, speaking for itself.
pub(super) fn creator(name: &CreatorName, generation: CreatorGeneration) -> Caller {
    Caller {
        actor: Actor::owner(),
        creator: Some(phux_core::block::Registered {
            name: name.clone(),
            generation,
        }),
        ..Caller::server()
    }
}

/// Whether a run may still be spoken about.
pub(super) const fn is_open(state: RunState) -> bool {
    matches!(
        state,
        RunState::Starting | RunState::Running | RunState::Stopping
    )
}

/// The declared flavor a block stands on.
pub(super) fn base_of(block: &Block) -> &phux_core::block::FlavorName {
    block.made_by.stands_on()
}
