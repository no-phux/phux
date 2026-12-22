//! Registering, and what a creator is told when it does.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::Stamp;
use phux_core::block::{BlockKey, Caller, CreatorGeneration, CreatorName, Facts, Home, Op, RunId};
use phux_resource::creator::{
    Contributed, Declaration, Limits, MAX_BLOCKS, MAX_EVENT_BYTES, MAX_LINE_BYTES, MAX_OPEN_ASKS,
    MAX_RECORD_BYTES, MAX_SNAPSHOT_BYTES, OnRecord, Ready, RefusedCode, Secret, ToCreator,
};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::conn::CREDIT;
use super::registry::{ConnId, Failed, Registration, Registry, base_of, is_open, store};
use super::{Around, Beside, Keep, ProofHash};

pub(super) fn hash(proof: &Secret) -> ProofHash {
    Sha256::digest(proof.as_bytes()).into()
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
                .is_some_and(|conn| !conn.inbox.is_empty())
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
        // From here on nothing fails, so none of it happens twice.
        if let Some(before) = before {
            self.say(before, ToCreator::CreatorReplaced);
            self.drop_conn(before, "its successor registered");
        }
        let runs = self.on_record(&name, proof.map(|_| line));
        // Only a run of its own line is its to lose. The others it was merely
        // offered: whoever has one may be back in a moment.
        let expected = runs.iter().filter(|_| proof.is_some());
        let expected = expected.map(|run| (run.block.block, run.run)).collect();
        let registered = Registration {
            generation,
            declaration: read.declaration,
            line,
            listed: linked,
            expected,
            waiting: BTreeMap::new(),
            closed: BTreeSet::new(),
        };
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.registered = Some(registered);
        }
        self.up.entry(name.clone()).or_default().insert(generation);
        if linked {
            self.ready
                .entry(name.clone())
                .or_default()
                .insert(generation);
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
        for block in ours {
            self.refresh_facts(block, now);
        }
        Ok(())
    }

    /// Refuse a connection and end it.
    pub(super) fn turn_away(&mut self, id: ConnId, code: RefusedCode, why: Vec<String>) {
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
        homes.copied().chain(up).collect()
    }

    /// The line a run began in. One nobody noted belongs to none.
    pub(super) fn home_of(&self, block: BlockKey, run: RunId) -> Option<ProofHash> {
        self.homes.get(&(block, run)).copied()
    }

    /// The runs a creator may take back: those that began in its line,
    /// whoever has them meanwhile, or without a proof every one nobody has.
    fn on_record(&self, name: &CreatorName, line: Option<ProofHash>) -> Vec<OnRecord> {
        let blocks = self.model.blocks();
        let ours = blocks.filter(|block| {
            let is_here = block.home == Home::Here;
            is_here && block.made_by.creator == *name
        });
        let runs = ours.filter_map(|block| {
            let run = block.run.as_ref()?;
            let home = self.home_of(block.key, run.id);
            let is_own = line.is_some() && home == line;
            let is_free = self.owner(block.key).is_none();
            let offered = is_own || (is_free && (line.is_none() || home.is_none()));
            if !run.state.may_be_running() || !offered {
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
    pub(super) fn refresh_facts(&mut self, key: BlockKey, now: Stamp) {
        self.unfit.remove(&key);
        let Some(block) = self.model.block(key).filter(|b| b.home == Home::Here) else {
            return;
        };
        let newest = self.conns_of(&block.made_by.creator);
        let newest = newest.max_by_key(|(_, at)| at.generation);
        let declared = newest.and_then(|(_, at)| at.declaration.flavor(base_of(block)));
        let Some(facts) = declared.map(|flavor| Facts {
            can_run_again: flavor.facts.can_run_again && block.external.is_none(),
            ..flavor.facts
        }) else {
            return;
        };
        if block.facts.known == facts {
            return;
        }
        let op = Op::SetFacts { block: key, facts };
        let changed = self.change(&Caller::server(), op, &[], Beside::default(), now);
        if changed.is_err() {
            self.unfit.insert(key);
        }
    }

    /// Everything it has was said. Runs of its own line that it did not take
    /// back are lost: they did not succeed, and they did not fail. One that
    /// was only starting may never have been asked for, so it is asked for
    /// again.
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
        let expected: Vec<_> = at.expected.iter().copied().collect();
        self.ready.entry(name).or_default().insert(generation);
        for (block, run) in expected {
            self.not_taken_back(generation, block, run, now)?;
            // Only now, so that a store that fails goes on where it stopped.
            if let Some(at) = self.registration_mut(id) {
                at.expected.remove(&(block, run));
            }
        }
        self.tell_released();
        Ok(())
    }

    fn not_taken_back(
        &mut self,
        generation: CreatorGeneration,
        key: BlockKey,
        run: RunId,
        now: Stamp,
    ) -> Result<(), Failed> {
        let left = self.model.block(key).and_then(|block| {
            let now = block.run.as_ref()?;
            let left = now.id == run && now.generation != generation && is_open(now.state);
            left.then_some(now.state)
        });
        let Some(state) = left.filter(|_| self.owner(key).is_none()) else {
            return Ok(());
        };
        let server = Caller::server();
        if state == phux_core::block::RunState::Starting {
            let op = Op::StartAgain {
                block: key,
                run,
                generation,
            };
            match self.change(&server, op, &[], Beside::default(), now) {
                // What the server runs itself keeps no notes of what it
                // started, so nobody can say whether it did.
                Err(Failed::Refused(_)) => {}
                other => return other.map(|_| ()),
            }
        }
        let op = Op::RunLost { block: key, run };
        match self.change(&server, op, &[], Beside::default(), now) {
            Err(Failed::Store(why)) => Err(Failed::Store(why)),
            _ => Ok(()),
        }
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
