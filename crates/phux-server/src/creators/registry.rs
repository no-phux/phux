//! What the registry holds, and the one way it changes a record.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use phux_core::block::{
    Applied, Block, BlockKey, BlockRef, Caller, Command, CreatorGeneration, CreatorName, Delta,
    Effect, Event, ExternalId, Filled, Given, Model, Op, Refusal, RunId, RunState, Withdrawn,
    apply,
};
use phux_core::{Actor, FreshKeys, InstanceId, OperationId, Stamp};
use phux_resource::creator::{Declaration, Refused, RunAt, Stop, ToCore, ToCreator};

use super::ask::Waits;
use super::conn::Credit;
use super::live::Live;
use super::request::May;
use super::{Around, Beside, Homes, Keep, News, Opening, Peer, ProofHash};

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
    /// Registrations that may speak.
    pub(super) up: Up,
    /// Those of them something may be started on.
    pub(super) ready: Up,
    /// The line each run began in. Stored: a run is given back to it.
    pub(super) homes: Homes,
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
    /// How many ids of its own each creator has used.
    pub(super) ids: BTreeMap<CreatorName, usize>,
}

/// Registrations by creator.
pub(super) type Up = BTreeMap<CreatorName, BTreeSet<CreatorGeneration>>;

/// Fresh keys, whoever makes them.
pub(super) struct Keys(Box<dyn FreshKeys>);

impl Keys {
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
        around: A,
        server: InstanceId,
        keys: Box<dyn FreshKeys>,
    ) -> Result<Self, Failed> {
        let saved = keep.saved_bytes().map_err(|error| store(&error))?;
        let homes = keep.homes().map_err(|error| store(&error))?;
        let mut ids: BTreeMap<CreatorName, usize> = BTreeMap::new();
        for external in model.clone().into_rows().externals {
            *ids.entry(external.creator).or_default() += 1;
        }
        Ok(Self {
            model,
            keep,
            around,
            server,
            keys: Keys(keys),
            conns: BTreeMap::new(),
            next: 1,
            up: Up::new(),
            ready: Up::new(),
            homes,
            live: BTreeMap::new(),
            waits: Waits::default(),
            told: BTreeMap::new(),
            openings: BTreeMap::new(),
            unfit: BTreeSet::new(),
            saved,
            ids,
        })
    }

    /// The records.
    #[must_use]
    pub const fn model(&self) -> &Model {
        &self.model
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
        self.add(name, peer, None)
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

    /// The newest registration of a creator that starts things.
    pub(super) fn newest(&self, creator: &CreatorName) -> Option<(ConnId, &Registration)> {
        let conns = self.conns.iter().filter(|(_, conn)| conn.name == *creator);
        let up = conns.filter_map(|(id, conn)| Some((*id, conn.registered.as_ref()?)));
        up.filter(|(_, at)| at.listed)
            .max_by_key(|(_, at)| at.generation)
    }

    /// The live connection that holds a block's run, and how it names it.
    pub(super) fn owner(&self, key: BlockKey) -> Option<(ConnId, RunAt)> {
        let block = self.model.block(key)?;
        let run = block.run.as_ref()?;
        let at = RunAt {
            block: key,
            run: run.id,
            generation: run.generation,
        };
        self.conn_of(&block.made_by.creator, run.generation)
            .map(|id| (id, at))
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
        let Some((id, at)) = self.owner(key) else {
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

    /// Apply one operation of the registry's own.
    pub(super) fn change(
        &mut self,
        caller: &Caller,
        op: Op,
        filled: &[Filled],
        beside: Beside,
        now: Stamp,
    ) -> Result<Applied, Failed> {
        self.change_beside(caller, op, filled, now, |_| beside)
    }

    /// [`Self::change`], where what goes beside it depends on its answer.
    pub(super) fn change_beside(
        &mut self,
        caller: &Caller,
        op: Op,
        filled: &[Filled],
        now: Stamp,
        beside: impl FnOnce(&Applied) -> Beside,
    ) -> Result<Applied, Failed> {
        let operation = OperationId::from_bytes(self.keys.fresh());
        let command = Command { operation, op };
        let may: May<'_> = &|_, _| true;
        self.carry_out(caller, &command, filled, may, now, |applied| {
            (beside(applied), BTreeMap::new())
        })
    }

    /// The one way a record changes: apply, store, remember, and only then
    /// act on it.
    pub(super) fn carry_out(
        &mut self,
        caller: &Caller,
        command: &Command,
        filled: &[Filled],
        may: May<'_>,
        now: Stamp,
        beside: impl FnOnce(&mut Applied) -> (Beside, BTreeMap<BlockKey, Opening>),
    ) -> Result<Applied, Failed> {
        let speaks = caller.creator.is_some();
        let given = Given {
            server: self.server,
            creators: if speaks { &self.up } else { &self.ready },
            filled,
            may,
            line1: false,
        };
        let mut applied = apply(&self.model, command, &given, caller, now, &mut *self.keys.0)
            .map_err(Failed::Refused)?;
        if applied.replayed {
            return Ok(applied);
        }
        let (mut beside, openings) = beside(&mut applied);
        beside.homes = self.new_homes(&applied);
        self.keep
            .commit(&applied.transition, &beside, now)
            .map_err(|error| store(&error))?;
        self.note(&applied, &beside);
        let ended = ending(&self.model, &command.op);
        self.model.commit(&applied.transition);
        self.openings.extend(openings);
        self.homes.extend(beside.homes.iter().copied());
        self.around
            .news(News::Committed(Box::new(applied.transition.clone())));
        if let Some(ended) = ended {
            self.around.news(ended);
        }
        for block in beside.forget.keys() {
            self.live.remove(block);
            self.around.news(News::Forget(*block));
        }
        self.act(&applied, now);
        Ok(applied)
    }

    /// The line each run that begins in this commit begins in.
    fn new_homes(&self, applied: &Applied) -> Vec<((BlockKey, RunId), ProofHash)> {
        let new = applied.transition.deltas.iter().filter_map(|delta| {
            let Delta::PutBlock(block) = delta else {
                return None;
            };
            let run = block.run.as_ref()?;
            let key = (block.key, run.id);
            let conn = self.conn_of(&block.made_by.creator, run.generation)?;
            let line = self.registration(conn)?.line;
            (!self.homes.contains_key(&key)).then_some((key, line))
        });
        new.collect()
    }

    /// Count what a commit adds, before the model has it.
    fn note(&mut self, applied: &Applied, beside: &Beside) {
        for delta in &applied.transition.deltas {
            match delta {
                Delta::PutExternal(row) if self.model.external(&row.creator, &row.id).is_none() => {
                    *self.ids.entry(row.creator.clone()).or_default() += 1;
                }
                Delta::PutSaved(block, _) => {
                    let saved = beside.saved.get(block);
                    let bytes = saved.map_or(0, |saved| saved.bytes.len() as u64);
                    self.saved.insert(*block, bytes);
                }
                Delta::DropSaved(block) | Delta::DropBlock(block) => {
                    self.saved.remove(block);
                }
                Delta::DropStop(block, run) => {
                    self.homes.remove(&(*block, *run));
                    self.told.remove(&(*block, *run));
                }
                Delta::PastRun(block, run) => {
                    self.homes.remove(&(*block, run.id));
                }
                _ => {}
            }
        }
    }

    /// Everything that follows from a commit.
    fn act(&mut self, applied: &Applied, now: Stamp) {
        for event in &applied.transition.events {
            if let Event::Left(block, _) = event {
                self.live.remove(block);
                self.unfit.remove(block);
                self.openings.remove(block);
                let model = &self.model;
                self.homes.retain(|(key, run), _| {
                    let mut stops = model.stops();
                    key != block || stops.any(|stop| (stop.block, stop.run.id) == (*key, *run))
                });
            }
        }
        for effect in &applied.effects {
            match effect {
                Effect::Start { block, run, .. } if block.host == self.model.host() => {
                    self.send_start(block.block, *run, now);
                }
                // One whose block is gone is said below, and again after
                // every registration.
                Effect::Stop { block, run, .. } if self.is_pending(block.block, *run) => {
                    self.around.news(News::Effect(effect.clone()));
                }
                Effect::Stop { block, force, .. } if block.host == self.model.host() => {
                    let how = how(*force);
                    if !self.tell(block.block, |at| ToCreator::BlockStop { at, how }) {
                        self.around.news(News::Effect(effect.clone()));
                    }
                }
                other => self.around.news(News::Effect(other.clone())),
            }
        }
        let deltas = &applied.transition.deltas;
        if deltas
            .iter()
            .any(|delta| matches!(delta, Delta::PutStop(_)))
        {
            let ids: Vec<_> = self.conns.keys().copied().collect();
            for id in ids {
                self.deliver_stops(id);
            }
        }
        let changed: Vec<_> = deltas
            .iter()
            .filter_map(|delta| match delta {
                Delta::PutBlock(block) if self.unfit.contains(&block.key) => Some(block.key),
                _ => None,
            })
            .collect();
        for block in changed {
            self.refresh_facts(block, now);
        }
        self.tell_released();
    }

    pub(super) fn is_pending(&self, block: BlockKey, run: RunId) -> bool {
        let mut stops = self.model.stops();
        stops.any(|stop| (stop.block, stop.run.id) == (block, run))
    }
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

/// The end of a run that an operation reports. `model` is from before it.
fn ending(model: &Model, op: &Op) -> Option<News> {
    let (block, run, outcome) = match op {
        Op::RunEnded {
            block,
            run,
            outcome,
        } => (*block, *run, outcome.clone()),
        Op::Withdraw {
            block,
            why: Withdrawn::Ended { outcome },
        } => {
            let run = model.block(*block)?.run.as_ref()?.id;
            (*block, run, super::take::known(outcome))
        }
        _ => return None,
    };
    Some(News::Ended {
        block,
        run,
        outcome,
    })
}

/// The declared flavor a block stands on.
pub(super) fn base_of(block: &Block) -> &phux_core::block::FlavorName {
    let made_by = &block.made_by;
    made_by.base.as_ref().unwrap_or(&made_by.flavor)
}
