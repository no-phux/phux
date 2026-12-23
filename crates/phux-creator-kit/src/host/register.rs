//! Registering, and taking runs back.

use phux_core::ProcIdentity;
use phux_core::block::{BlockKey, CreatorGeneration, CreatorName, EndsWith, Home, RunId, RunState};
use phux_resource::creator::{
    Declaration, OnRecord, Ready, Refused, RefusedCode, RunAnswer, RunAt, Secret, Start,
    StartHints, Stop, ToCreator,
};
use serde_json::Value;

use super::records::base_of;
use super::{State, is_open};

/// Registrations that follow from one another. Whoever knows the proof is
/// the next one.
pub(super) struct Lineage {
    pub(super) creator: CreatorName,
    pub(super) proof: Secret,
}

impl State {
    pub(super) fn register(&mut self, id: u32, declaration: &Value, proof: Option<&Secret>) {
        let Some(conn) = self.conns.get(&id) else {
            return;
        };
        let name = conn.name.clone();
        if conn.generation.is_some() {
            self.faults.push(format!("{name} registered twice"));
            return;
        }
        let read = match Declaration::read(declaration) {
            Ok(read) if read.declaration.name == name => read,
            Ok(read) => {
                let why = format!("installed as {name}, not {}", read.declaration.name);
                return self.refuse(id, RefusedCode::Name, vec![why]);
            }
            Err(faults) => {
                let why = faults.iter().map(ToString::to_string).collect();
                return self.refuse(id, RefusedCode::Declaration, why);
            }
        };
        let Ok(line) = self.line_of(&name, proof) else {
            let why = "that proof was never given to it".to_owned();
            return self.refuse(id, RefusedCode::Proof, vec![why]);
        };
        self.notes
            .extend(read.notes.iter().map(ToString::to_string));
        self.replace(line);
        let generation = self.records.generations.entry(name.clone()).or_default();
        *generation = generation.next();
        let generation = *generation;
        self.lines_of.insert((name.clone(), generation), line);
        let runs = self.on_record(&name, proof.map(|_| line));
        // Only a run of its own line is its to lose. The others it was merely
        // offered: whoever has one may be back in a moment.
        let expected = if proof.is_some() {
            runs.iter().map(|run| (run.block.block, run.run)).collect()
        } else {
            Vec::new()
        };
        let proof_given = self.lines[line].proof.clone();
        let ready = Ready {
            generation,
            proof: proof_given,
            host: self.records.model().host(),
            server: self.records.server,
            limits: self.limits(),
            runs,
        };
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.declaration = Some(read.declaration);
            conn.generation = Some(generation);
            conn.line = Some(line);
            conn.expected = expected;
        }
        self.refresh_facts(&name);
        self.say(id, &ToCreator::CreatorReady(ready));
        self.deliver_stops(id);
    }

    pub(super) fn refuse(&mut self, id: u32, code: RefusedCode, why: Vec<String>) {
        self.faults.push(format!("refused: {}", why.join("; ")));
        self.say(id, &ToCreator::CreatorRefused { code, why });
        self.gone(id);
    }

    /// The line a registration continues, or a new one. A proof nobody gave
    /// it is refused, not taken for none.
    fn line_of(&mut self, name: &CreatorName, proof: Option<&Secret>) -> Result<usize, ()> {
        if let Some(proof) = proof {
            let mut lines = self.lines.iter();
            let found = lines.position(|line| line.creator == *name && line.proof.matches(proof));
            return found.ok_or(());
        }
        let proof = self.secret();
        self.lines.push(Lineage {
            creator: name.clone(),
            proof,
        });
        Ok(self.lines.len() - 1)
    }

    /// A successor is here, so the connection before it is over, whether or
    /// not core had noticed.
    fn replace(&mut self, line: usize) {
        let old = self.conns.iter().find(|(_, conn)| conn.line == Some(line));
        if let Some(id) = old.map(|(id, _)| *id) {
            self.say(id, &ToCreator::CreatorReplaced);
            self.drop_conn(id);
        }
    }

    /// The runs a creator may take back: those of every registration it
    /// follows from, or every one nobody holds.
    fn on_record(&self, name: &CreatorName, line: Option<usize>) -> Vec<OnRecord> {
        let model = self.records.model();
        let ours = model
            .blocks()
            .filter(|block| block.made_by.creator == *name && block.home == Home::Here);
        ours.filter_map(|block| {
            let run = block.run.as_ref()?;
            let over = matches!(run.state, RunState::Ended | RunState::Failed);
            // The line a run began in owns it, whoever has it meanwhile.
            let home = self.home_of(block.key, run.id, run.generation);
            let theirs = line.is_none() || home.is_none() || home == line;
            let held = self.owner(block.key).is_some() && (line.is_none() || home != line);
            if over || !theirs || held {
                return None;
            }
            let (flavor, contributed) = base_of(block);
            Some(OnRecord {
                block: self.records.here(block.key),
                run: run.id,
                flavor,
                contributed,
                external: block.external.clone(),
                state: run.state,
            })
        })
        .collect()
    }

    /// A creator that was updated may declare other facts.
    fn refresh_facts(&mut self, name: &CreatorName) {
        let Some(declaration) = self
            .registered(name)
            .and_then(|conn| conn.declaration.clone())
        else {
            return;
        };
        let blocks = self.records.model().blocks();
        let stale: Vec<_> = blocks
            .filter(|block| block.made_by.creator == *name)
            .filter_map(|block| {
                let (base, _) = base_of(block);
                let mut facts = declaration.flavor(&base)?.facts;
                facts.can_run_again &= block.external.is_none();
                (block.facts.known != facts).then_some((block.key, facts))
            })
            .collect();
        for (key, facts) in stale {
            let changed = self.records.change(key, |block| block.facts = facts.into());
            if let Err(refused) = changed {
                self.faults.push(format!("{name}: {refused}"));
            }
        }
    }

    /// Whatever it comes to, the creator is told: one that heard nothing
    /// would go on with something nobody can see.
    pub(super) fn resume(
        &mut self,
        id: u32,
        at: RunAt,
        proc: Option<ProcIdentity>,
    ) -> Result<(), Refused> {
        let resumed = self.resumed(id, at, proc);
        let answer = resumed.clone().unwrap_or(RunAnswer::Over);
        let is_kept = matches!(answer, RunAnswer::Kept { .. });
        self.say(id, &ToCreator::RunAnswered { at, answer });
        if is_kept {
            self.stop_again(at.block);
        }
        self.deliver_stops(id);
        resumed.map(|_| ())
    }

    /// Whoever takes back a run that was to stop is told so again.
    pub(super) fn stop_again(&mut self, block: BlockKey) {
        let run = self.records.run(block);
        if run.is_none_or(|run| run.state != RunState::Stopping) {
            return;
        }
        let how = self.stops.get(&block).copied();
        let how = how.unwrap_or(Stop::Ask { within_ms: 1000 });
        if let Some((id, at)) = self.owner(block) {
            self.say(id, &ToCreator::BlockStop { at, how });
        }
    }

    fn resumed(
        &mut self,
        id: u32,
        at: RunAt,
        proc: Option<ProcIdentity>,
    ) -> Result<RunAnswer, Refused> {
        if self.records.stop(at.block, at.run).is_some() {
            return Ok(RunAnswer::ClosedHere);
        }
        let Some(block) = self.records.model().block(at.block) else {
            return Ok(RunAnswer::Over);
        };
        if self.conns.get(&id).map(|conn| &conn.name) != Some(&block.made_by.creator) {
            return Err(Refused::new("it is not its own"));
        }
        let run = block.run.as_deref().map(|run| (run.id, run.state));
        let holdable = run.is_some_and(|(run, state)| {
            run == at.run && (is_open(state) || state == RunState::Lost)
        });
        if !holdable {
            return Ok(RunAnswer::Over);
        }
        if let Some(generation) = self.kept_from(id, at.block) {
            return Ok(RunAnswer::HeldElsewhere { generation });
        }
        self.take_back(at.block, at.generation)?;
        self.set_proc(id, at, proc)?;
        Ok(RunAnswer::Kept {
            logs: self.logs(at.block),
        })
    }

    /// The line a run began in. A run nobody noted, from before there were
    /// lines, belongs to none.
    fn home_of(&self, block: BlockKey, run: RunId, generation: CreatorGeneration) -> Option<usize> {
        let noted = self.homes.get(&(block, run)).copied();
        noted.or_else(|| {
            let creator = &self.records.model().block(block)?.made_by.creator;
            self.lines_of.get(&(creator.clone(), generation)).copied()
        })
    }

    /// The registration that keeps a run from connection `id`, if one does.
    ///
    /// Another live one does, unless the run began in this one's own line.
    /// Then that other took it while its owner was away. It loses it now, and
    /// is told.
    pub(super) fn kept_from(&mut self, id: u32, block: BlockKey) -> Option<CreatorGeneration> {
        let (owner, held) = self.owner(block).filter(|(owner, _)| *owner != id)?;
        let home = self.home_of(block, held.run, held.generation);
        let conn = self.conns.get(&id)?;
        if home.is_none() || home != conn.line {
            self.told_held(id, block);
            return Some(held.generation);
        }
        let generation = conn.generation?;
        let answer = RunAnswer::HeldElsewhere { generation };
        self.told_held(owner, block);
        self.say(owner, &ToCreator::RunAnswered { at: held, answer });
        None
    }

    /// Give a run to a registration. One that was starting has started: its
    /// creator says so.
    pub(super) fn take_back(
        &mut self,
        block: BlockKey,
        generation: CreatorGeneration,
    ) -> Result<(), Refused> {
        self.records.set_run(block, |run| {
            run.generation = generation;
            if run.state != RunState::Stopping {
                run.state = RunState::Running;
            }
        })
    }

    /// Record a run's process. From a program of its own that is a claim,
    /// and a stale number could name anyone's shell, so it counts only once
    /// this host has seen the process itself.
    pub(super) fn set_proc(
        &mut self,
        id: u32,
        at: RunAt,
        proc: Option<ProcIdentity>,
    ) -> Result<(), Refused> {
        let Some(proc) = proc else {
            return Ok(());
        };
        let linked = self.conns.get(&id).is_some_and(|conn| conn.linked);
        if !linked && !self.seen.contains(&proc) {
            self.notes.push(format!("process {} not seen", proc.pid));
            return Ok(());
        }
        self.records
            .set_run(at.block, |run| run.proc = Some(proc.into()))
    }

    /// Whoever speaks owns the block and names its own registration.
    pub(super) fn check_generation(&self, id: u32, at: RunAt) -> Result<(), Refused> {
        let conn = self.conns.get(&id);
        let ours = conn.is_some_and(|conn| conn.generation == Some(at.generation));
        if !ours {
            return Err(Refused::new(format!(
                "names registration {}",
                at.generation
            )));
        }
        let block = self.records.model().block(at.block);
        let block = block.ok_or_else(|| Refused::new("no such block"))?;
        if conn.is_some_and(|conn| conn.name != block.made_by.creator) {
            return Err(Refused::new("speaks about a block that is not its own"));
        }
        Ok(())
    }

    /// Runs of its own line that it did not take back are lost: they did not
    /// succeed, and they did not fail. One that was only starting may never
    /// have been asked for, so it is asked for again.
    pub(super) fn list_done(&mut self, id: u32, generation: CreatorGeneration) {
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        conn.listed = true;
        for (key, run) in std::mem::take(&mut conn.expected) {
            let now = self.records.run(key);
            let left = now
                .filter(|now| now.id == run && now.generation != generation && is_open(now.state))
                .map(|now| now.state);
            let Some(state) = left.filter(|_| self.owner(key).is_none()) else {
                continue;
            };
            let block = self.records.model().block(key);
            let ends_with = block.map(|block| block.facts.ends_with);
            // What the server runs itself keeps no notes of what it started.
            if state == RunState::Starting && ends_with != Some(EndsWith::Server) {
                self.start_over(id, key, run, generation);
                continue;
            }
            let lost = self.records.set_run(key, |run| run.state = RunState::Lost);
            if let Err(refused) = lost {
                self.faults.push(format!("losing a run: {refused}"));
            }
            self.release(key);
        }
    }

    fn start_over(&mut self, id: u32, key: BlockKey, run: RunId, generation: CreatorGeneration) {
        let Some(start) = self.starts.get(&(key, run)).cloned() else {
            return;
        };
        let owned = self.records.set_run(key, |run| run.generation = generation);
        if let Err(refused) = owned {
            self.faults.push(format!("starting again: {refused}"));
        }
        // Neither is stored, and the way in was for the first try.
        let start = Box::new(Start {
            size: None,
            hints: StartHints::default(),
            access: Some(self.access_for(key)),
            ..start
        });
        self.starts.insert((key, run), (*start).clone());
        self.say(id, &ToCreator::BlockStart { generation, start });
    }
}
