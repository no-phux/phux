//! Registering, and what a creator is told when it does.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::Stamp;
use phux_core::block::{
    BlockKey, CreatorGeneration, CreatorName, Facts, Home, Op, RunId, RunState,
};
use phux_resource::creator::{
    Contributed, Declaration, Limits, MAX_BLOCKS, MAX_EVENT_BYTES, MAX_LINE_BYTES, MAX_OPEN_ASKS,
    MAX_RECORD_BYTES, MAX_SNAPSHOT_BYTES, OnRecord, Ready, RefusedCode, Secret, ToCreator,
};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::conn::CREDIT;
use super::registry::{ConnId, Failed, Registration, Registry, base_of, is_open, store};
use super::{Around, Keep, News, ProofHash};

pub(super) fn hash(proof: &Secret) -> ProofHash {
    Sha256::digest(proof.as_bytes()).into()
}

/// Whether everything it said was taken.
fn is_heard(conn: &super::registry::Conn) -> bool {
    conn.said.as_ref().is_none_or(super::Said::is_empty)
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// The first message on a connection.
    ///
    /// Only a store that fails is an error: the message then waits. Whatever
    /// else is wrong ends the connection.
    pub(super) fn register(
        &mut self,
        id: ConnId,
        declaration: &Value,
        proof: Option<&Secret>,
        now: Stamp,
    ) -> Result<(), Failed> {
        let Some(conn) = self.conns.get(&id) else {
            return Ok(());
        };
        let name = conn.name.clone();
        let linked = conn.credit.is_none();
        if conn.registered.is_some() {
            return Err(Failed::Not("it is registered already".to_owned()));
        }
        let read = match Declaration::read(declaration) {
            Ok(read) if read.declaration.name == name => read,
            Ok(read) => {
                let why = format!("installed as {name}, not {}", read.declaration.name);
                self.turn_away(id, RefusedCode::Name, vec![why]);
                return Ok(());
            }
            Err(faults) => {
                let why = faults.iter().map(ToString::to_string).collect();
                self.turn_away(id, RefusedCode::Declaration, why);
                return Ok(());
            }
        };
        let given = match proof {
            None => Secret::from_bytes(self.keys.secret()),
            Some(proof) => {
                let known = self.keep.knows_proof(&name, &hash(proof));
                if !known.map_err(|error| store(&error))? {
                    let why = "that proof was never given to it, or was cancelled".to_owned();
                    self.turn_away(id, RefusedCode::Proof, vec![why]);
                    return Ok(());
                }
                proof.clone()
            }
        };
        let line = hash(&given);
        let before = self.conns_of(&name).find(|(_, at)| at.line == line);
        let before = before.map(|(before, _)| before);
        if let Some(before) = before {
            // What it said is older than this, and must not be lost to it.
            self.pump(before, now);
            if self
                .conns
                .get(&before)
                .is_some_and(|conn| !conn.inbox.is_empty() || !is_heard(conn))
            {
                return Err(Failed::Store("what came before is not stored".to_owned()));
            }
        }
        let text = declaration.to_string();
        let held = self.held_lines(&name);
        let generation = self
            .keep
            .register(&name, &text, line, &held, now)
            .map_err(|error| store(&error))?;
        self.writes += 1;
        // From here on nothing fails, so none of it happens twice.
        if let Some(before) = before {
            self.say(before, ToCreator::CreatorReplaced);
            self.drop_conn(before, "its successor registered");
        }
        let runs = self.on_record(&name, line, proof.is_some());
        // Only what is of its own line is its to lose, or what nobody can
        // prove is theirs. The rest it was merely offered: whoever has it may
        // be back in a moment.
        let expected = runs.iter().map(|run| (run.block.block, run.run));
        let expected = expected.filter(|run| self.is_claimed_by(&name, *run, &line));
        let expected = expected.collect();
        let registered = Registration {
            generation,
            declaration: read.declaration,
            line,
            listed: linked,
            expected,
            waiting: BTreeMap::new(),
            closed: BTreeSet::new(),
            shows: BTreeMap::new(),
        };
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.registered = Some(registered);
        }
        self.up.entry(name.clone()).or_default().insert(generation);
        if linked {
            self.is_up(name.clone(), generation);
        }
        self.say(
            id,
            ToCreator::CreatorReady(Ready {
                generation,
                proof: given,
                host: self.model.host(),
                server: self.server,
                limits: LIMITS,
                runs,
            }),
        );
        self.deliver_stops(id);
        let blocks = self.model.blocks();
        let ours: Vec<_> = blocks
            .filter(|block| block.made_by.creator == name)
            .map(|block| block.key)
            .collect();
        self.refresh_facts(&ours, now);
        Ok(())
    }

    /// This connection of `name` says what its blocks do from now on.
    fn is_up(&mut self, name: CreatorName, generation: CreatorGeneration) {
        self.ready
            .entry(name.clone())
            .or_default()
            .insert(generation);
        self.around.news(News::Up(name));
    }

    /// Refuse a connection and end it.
    pub fn turn_away(&mut self, id: ConnId, code: RefusedCode, why: Vec<String>) {
        let reason = format!("it was refused: {}", why.join("; "));
        self.say(id, ToCreator::CreatorRefused { code, why });
        self.drop_conn(id, &reason);
    }

    fn conns_of(&self, name: &CreatorName) -> impl Iterator<Item = (ConnId, &Registration)> {
        let conns = self
            .conns
            .iter()
            .filter(move |(_, conn)| conn.name == *name);
        conns.filter_map(|(id, conn)| Some((*id, conn.registered.as_ref()?)))
    }

    /// The lines of a creator that something depends on.
    fn held_lines(&self, name: &CreatorName) -> BTreeSet<ProofHash> {
        let blocks = self.model.blocks();
        let blocks = blocks.filter(|block| block.made_by.creator == *name);
        let runs = blocks.filter_map(|block| Some((block.key, block.run.as_ref()?.id)));
        let stops = self.model.stops().filter(|stop| stop.creator == *name);
        let stops = stops.map(|stop| (stop.block, stop.run.id));
        let homes = runs.chain(stops).filter_map(|run| self.homes.get(&run));
        let up = self.conns_of(name).map(|(_, at)| at.line);
        let homes = homes.flat_map(|lines| [lines.began, lines.last]);
        homes.chain(up).collect()
    }

    /// Whether a line answers for a run: it had it, or nobody can prove any
    /// more that it is theirs. After a cancelled proof, or for a run nobody
    /// noted, that is the first one to register.
    fn is_claimed_by(&self, name: &CreatorName, run: (BlockKey, RunId), line: &ProofHash) -> bool {
        self.homes.get(&run).is_none_or(|lines| {
            let is_lost = |line: &ProofHash| !self.is_provable(name, line);
            lines.has(line) || (is_lost(&lines.began) && is_lost(&lines.last))
        })
    }

    /// The runs a creator may take back: those of its own line, also when
    /// another has them meanwhile, and without a proof every one nobody has.
    fn on_record(&self, name: &CreatorName, line: ProofHash, is_proven: bool) -> Vec<OnRecord> {
        let blocks = self.model.blocks();
        let ours = blocks.filter(|block| {
            let is_here = block.home == Home::Here;
            is_here && block.made_by.creator == *name
        });
        let runs = ours.filter_map(|block| {
            let run = block.run.as_ref()?;
            let key = (block.key, run.id);
            let is_own = self
                .homes
                .get(&key)
                .is_some_and(|lines| lines.began == line);
            let is_free = self.owner(block.key).is_none();
            let is_theirs = !is_proven || self.is_claimed_by(name, key, &line);
            if !run.state.may_be_running() || !(is_own || (is_free && is_theirs)) {
                return None;
            }
            let made_by = &block.made_by;
            Some(OnRecord {
                block: self.here(block.key),
                run: run.id,
                flavor: base_of(block).clone(),
                contributed: made_by.from.clone().map(|from| Contributed {
                    flavor: made_by.flavor.clone(),
                    from,
                }),
                external: block.external.clone(),
                state: run.state,
            })
        });
        runs.collect()
    }

    /// A creator that was updated may declare other facts. Those a block does
    /// not fit now are tried again when it changes, and so are those that
    /// could not be stored.
    pub(super) fn refresh_facts(&mut self, keys: &[BlockKey], now: Stamp) {
        let mut stale = Vec::new();
        for key in keys {
            self.unfit.remove(key);
            if let Some(facts) = self.new_facts(*key) {
                let op = Op::SetFacts { block: *key, facts };
                stale.push((*key, vec![op]));
            }
        }
        let ops: Vec<_> = stale.iter().map(|(_, op)| op.clone()).collect();
        let unfit = self.change_all(&ops, now);
        let unfit = unfit.unwrap_or_else(|_| (0..stale.len()).collect());
        self.unfit.extend(unfit.into_iter().map(|n| stale[n].0));
    }

    /// The facts its creator declares for a block now, if they are new.
    fn new_facts(&self, key: BlockKey) -> Option<Facts> {
        let block = self.model.block(key).filter(|b| b.home == Home::Here)?;
        let newest = self.conns_of(&block.made_by.creator);
        let (_, newest) = newest.max_by_key(|(_, at)| at.generation)?;
        let flavor = newest.declaration.flavor(base_of(block))?;
        let facts = Facts {
            can_run_again: flavor.facts.can_run_again && block.external.is_none(),
            ..flavor.facts
        };
        (block.facts.known != facts).then_some(facts)
    }

    /// Everything it has was said. Runs of its own line that it did not take
    /// back are lost: they did not succeed, and they did not fail. One that
    /// was only starting may never have been asked for, so it is asked for
    /// again. All of that is one commit: a creator can have thousands.
    pub(super) fn list_done(&mut self, id: ConnId, now: Stamp) -> Result<(), Failed> {
        let Some(conn) = self.conns.get_mut(&id) else {
            return Ok(());
        };
        let name = conn.name.clone();
        let Some(at) = conn.registered.as_mut() else {
            return Ok(());
        };
        at.listed = true;
        let generation = at.generation;
        let expected = at.expected.clone();
        self.is_up(name, generation);
        let left = expected
            .into_iter()
            .filter_map(|(block, run)| self.not_taken_back(generation, block, run));
        self.change_all(&left.collect::<Vec<_>>(), now)?;
        // Only now, so that it is done again when it could not be stored.
        if let Some(at) = self.registration_mut(id) {
            at.expected.clear();
        }
        self.tell_released();
        Ok(())
    }

    /// What to do about a run nobody took back, the best first.
    fn not_taken_back(
        &self,
        generation: CreatorGeneration,
        block: BlockKey,
        run: RunId,
    ) -> Option<Vec<Op>> {
        let now = self.model.block(block)?.run.as_ref()?;
        let is_left = now.id == run && now.generation != generation && is_open(now.state);
        if !is_left || self.owner(block).is_some() {
            return None;
        }
        let lost = Op::RunLost { block, run };
        if now.state != RunState::Starting {
            return Some(vec![lost]);
        }
        // What the server runs itself keeps no notes of what it started, so
        // nobody can say whether it did, and core refuses to ask again.
        let again = Op::StartAgain {
            block,
            run,
            generation,
        };
        Some(vec![again, lost])
    }

    /// The owner thinks that someone else has a creator's proof. Every proof
    /// it was given is worth nothing from now on, and every connection of its
    /// name ends. The creator can only start anew, without a proof, and is
    /// then offered every run nobody has.
    ///
    /// Whoever stole the proof can do that too, if it can connect under that
    /// name: this takes the proof from it, not the name.
    ///
    /// # Errors
    ///
    /// [`Failed::Store`]; every proof still counts.
    pub fn cancel_proofs(&mut self, creator: &CreatorName) -> Result<(), Failed> {
        self.keep
            .cancel_proofs(creator)
            .map_err(|error| store(&error))?;
        let ids: Vec<_> = self.conns_of(creator).map(|(id, _)| id).collect();
        for id in ids {
            let why = "its owner cancelled its proof".to_owned();
            self.turn_away(id, RefusedCode::Proof, vec![why]);
        }
        Ok(())
    }
}

const LIMITS: Limits = Limits {
    line: MAX_LINE_BYTES as u64,
    record: MAX_RECORD_BYTES as u64,
    snapshot: MAX_SNAPSHOT_BYTES as u64,
    event: MAX_EVENT_BYTES as u64,
    asks: MAX_OPEN_ASKS as u64,
    blocks: MAX_BLOCKS as u64,
    credit: CREDIT,
};
