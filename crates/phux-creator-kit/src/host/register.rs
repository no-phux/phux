//! Registering, announcing and taking runs back.

use phux_core::ProcIdentity;
use phux_core::block::{
    ActsFor, Attribution, BlockKey, CreatorGeneration, CreatorName, Evidence, Facts, Home, Party,
    RunId, RunState,
};
use phux_resource::creator::{
    Announce, Announced, Answered, Declaration, OnRecord, Ready, Refused, Role, RunAt, ToCreator,
    Withdrawn,
};
use serde_json::Value;

use super::live::{Live, is_said_to_be_a_person};
use super::records::NewRow;
use super::{State, is_open};

impl State {
    pub(super) fn register(
        &mut self,
        id: u32,
        declaration: &Value,
        last: Option<CreatorGeneration>,
    ) {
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
                return self.refuse(id, vec![why]);
            }
            Err(faults) => {
                let why = faults.iter().map(ToString::to_string).collect();
                return self.refuse(id, why);
            }
        };
        self.notes
            .extend(read.notes.iter().map(ToString::to_string));
        let generation = self.records.generations.entry(name.clone()).or_default();
        *generation = generation.next();
        let generation = *generation;
        let runs = self.on_record(&name, last);
        let expected = runs.iter().map(|run| (run.block.block, run.run)).collect();
        let ready = Ready {
            generation,
            host: self.records.model().host(),
            server: self.records.server,
            limits: self.limits(),
            runs,
        };
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.declaration = Some(read.declaration);
            conn.generation = Some(generation);
            conn.expected = expected;
        }
        self.refresh_facts(&name);
        self.say(id, &ToCreator::CreatorReady(ready));
    }

    fn refuse(&mut self, id: u32, why: Vec<String>) {
        self.faults.push(format!("refused: {}", why.join("; ")));
        self.say(id, &ToCreator::CreatorRefused { why });
        self.gone(id);
    }

    /// The runs a creator is down for: those of its last registration, or
    /// every one nobody holds.
    fn on_record(&self, name: &CreatorName, last: Option<CreatorGeneration>) -> Vec<OnRecord> {
        let model = self.records.model();
        let ours = model
            .blocks()
            .filter(|block| block.made_by.creator == *name && block.home == Home::Here);
        ours.filter_map(|block| {
            let run = block.run.as_ref()?;
            let over = matches!(run.state, RunState::Ended | RunState::Failed);
            let theirs = last.is_none_or(|last| run.generation == last);
            if over || !theirs || self.owner(block.key).is_some() {
                return None;
            }
            Some(OnRecord {
                block: self.records.here(block.key),
                run: run.id,
                flavor: block.made_by.flavor.clone(),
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
                let mut facts = declaration.flavor(&block.made_by.flavor)?.facts;
                facts.can_run_again &= block.external.is_none();
                (block.facts.known != facts).then_some((block.key, facts))
            })
            .collect();
        for (key, facts) in stale {
            let changed = self.records.change(key, |block| block.facts = facts.into());
            self.note_refusal(name, changed);
        }
    }

    fn note_refusal(&mut self, name: &CreatorName, changed: Result<(), Refused>) {
        if let Err(refused) = changed {
            self.faults.push(format!("{name}: {refused}"));
        }
    }

    pub(super) fn announce(&mut self, id: u32, announce: Announce) {
        let external = announce.external.clone();
        let answer = self.announced(id, announce);
        if let Err(refused) = &answer {
            self.faults
                .push(format!("announcing {external}: {refused}"));
        }
        let answer = Answered::from(answer);
        self.say(id, &ToCreator::BlockAnnounced { external, answer });
    }

    fn announced(&mut self, id: u32, announce: Announce) -> Result<Announced, Refused> {
        let conn = self.conns.get(&id);
        let known = conn.and_then(|conn| {
            let declaration = conn.declaration.as_ref()?;
            let facts = declaration
                .flavor(&announce.flavor)
                .map(|flavor| flavor.facts);
            Some((conn.name.clone(), conn.generation?, facts))
        });
        let (name, generation, facts) = known.ok_or_else(|| Refused::new("not registered"))?;
        let facts = facts.ok_or_else(|| Refused::new("the flavor is not declared"))?;
        announce.status.check()?;
        let again = announce
            .again
            .clone()
            .map(|by| by.vouched(&name))
            .transpose()?;
        let asked_for = again.as_ref().is_some_and(is_said_to_be_a_person);
        let row = self
            .records
            .model()
            .external(&name, &announce.external)
            .cloned();
        if let Some(row) = &row
            && let Some(closed) = row.closed
        {
            let block = self.records.here(row.block);
            if !asked_for {
                return Ok(Announced::ClosedHere { block, closed });
            }
            self.records.reopen(&name, &announce.external)?;
        }
        let key = row.map(|row| row.block);
        if let Some(key) = key.filter(|key| self.records.model().block(*key).is_some()) {
            return self.announced_again(id, key, generation, announce, &name);
        }
        self.announced_first(key, generation, facts, announce, &name)
    }

    fn announced_first(
        &mut self,
        key: Option<BlockKey>,
        generation: CreatorGeneration,
        facts: Facts,
        announce: Announce,
        name: &CreatorName,
    ) -> Result<Announced, Refused> {
        let acts_for = acts_for(announce.acts_for, name)?;
        let started_by = match announce.started_by {
            Some(claim) => claim.vouched(name)?,
            None => Attribution {
                party: Party::Unknown.into(),
                evidence: Evidence::Vouched { by: name.clone() }.into(),
                label: None,
            },
        };
        let (key, run) = self.records.add(NewRow {
            key,
            creator: name.clone(),
            flavor: announce.flavor,
            facts: Facts {
                can_run_again: false,
                ..facts
            },
            name: announce.name,
            session: announce.session,
            bound_to: announce.bound_to,
            runs_in: announce.runs_in,
            started_by,
            acts_for,
            reach: announce.reach,
            external: Some(announce.external),
            generation,
            state: RunState::Running,
        })?;
        self.live.insert(
            key,
            Live {
                status: announce.status,
                ..Live::default()
            },
        );
        let block = self.records.here(key);
        Ok(Announced::New { block, run })
    }

    /// Only its name, state, reach and whose work it does may change.
    fn announced_again(
        &mut self,
        id: u32,
        key: BlockKey,
        generation: CreatorGeneration,
        announce: Announce,
        name: &CreatorName,
    ) -> Result<Announced, Refused> {
        let block = self.records.here(key);
        if let Some((owner, at)) = self.owner(key)
            && owner != id
        {
            let generation = at.generation;
            return Ok(Announced::HeldElsewhere { block, generation });
        }
        let acts_for = acts_for(announce.acts_for, name)?;
        self.records.change(key, |block| {
            block.name = announce.name;
            block.reach = announce.reach;
            block.acts_for = acts_for.into();
            if let Some(run) = &mut block.run {
                run.generation = generation;
                run.state = RunState::Running;
            }
        })?;
        self.live.entry(key).or_default().status = announce.status;
        let run = self.records.run(key).map_or(RunId::ZERO, |run| run.id);
        Ok(Announced::Known { block, run })
    }

    pub(super) fn resume(&mut self, id: u32, at: RunAt, proc: Option<ProcIdentity>) {
        let resumed = self.resumed(id, at, proc);
        if let Err(refused) = resumed {
            self.faults.push(format!("resuming a run: {refused}"));
        }
    }

    fn resumed(&mut self, id: u32, at: RunAt, proc: Option<ProcIdentity>) -> Result<(), Refused> {
        self.check_generation(id, at)?;
        let run = self.records.run(at.block);
        let run = run.ok_or_else(|| Refused::new("no such block"))?;
        let holdable = is_open(run.state) || run.state == RunState::Lost;
        if run.id != at.run || !holdable {
            return Err(Refused::new("that run is over"));
        }
        if self.owner(at.block).is_some_and(|(owner, _)| owner != id) {
            return Err(Refused::new("another registration holds it"));
        }
        self.records.set_run(at.block, |run| {
            run.generation = at.generation;
            run.proc = proc.map(Into::into);
            if run.state == RunState::Lost {
                run.state = RunState::Running;
            }
        })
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

    /// Runs the creator was told about and did not take back are lost. They
    /// did not succeed, and they did not fail.
    pub(super) fn list_done(&mut self, id: u32, generation: CreatorGeneration) {
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        if conn.generation != Some(generation) {
            self.faults
                .push("a list from an old registration".to_owned());
            return;
        }
        conn.listed = true;
        for (key, run) in std::mem::take(&mut conn.expected) {
            let left = self.records.run(key).is_some_and(|now| {
                now.id == run && now.generation != generation && is_open(now.state)
            });
            if left && self.owner(key).is_none() {
                let lost = self.records.set_run(key, |run| run.state = RunState::Lost);
                if let Err(refused) = lost {
                    self.faults.push(format!("losing a run: {refused}"));
                }
            }
        }
    }

    pub(super) fn withdraw(&mut self, at: RunAt, why: &Withdrawn) {
        if let Withdrawn::Ended { outcome } = why {
            self.ended.insert((at.block, at.run), outcome.clone());
        } else {
            self.live.remove(&at.block);
        }
        if let Err(refused) = self.records.remove(at.block, false) {
            self.faults.push(format!("withdrawing: {refused}"));
        }
    }
}

fn acts_for(role: Role, name: &CreatorName) -> Result<ActsFor, Refused> {
    Ok(match role {
        Role::Unknown => ActsFor::Unknown,
        Role::Shared => ActsFor::Shared,
        Role::One(claim) => ActsFor::One(claim.vouched(name)?.into()),
    })
}
