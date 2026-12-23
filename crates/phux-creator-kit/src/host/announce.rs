//! Things that already existed, and how a block leaves.

use std::collections::BTreeMap;

use phux_core::block::{
    ActsFor, Attribution, BlockKey, CreatorGeneration, CreatorName, Evidence, ExternalId, Extra,
    Facts, Party, PendingStop, Reach, RunId, RunState,
};
use phux_core::{OperationId, Stamp};
use phux_resource::creator::{
    Announce, Announced, Answered, Clear, Gone, GoneWhy, MAX_BLOCKS, Refused, Role, RunAt, Status,
    Stop, Tag, ToCreator, Withdrawn, vouched,
};

use super::live::{Live, is_said_to_be_a_person};
use super::records::NewRow;
use super::take::known;
use super::{State, is_open};

impl State {
    pub(super) fn announce(&mut self, id: u32, announce: Announce) {
        let external = announce.external.clone();
        let answer = self.announced(id, announce);
        if let Err(refused) = &answer {
            self.faults
                .push(format!("announcing {external}: {refused}"));
        }
        let block = answer.as_ref().ok().and_then(Announced::owned);
        let answer = Answered::from(answer);
        self.say(id, &ToCreator::BlockAnnounced { external, answer });
        if let Some((block, _)) = block {
            self.stop_again(block);
        }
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
        announce.check()?;
        let again = announce
            .again
            .clone()
            .map(|by| vouched(by, &name))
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
        self.has_room(name)?;
        let acts_for = acts_for(announce.acts_for.unwrap_or_default(), name)?;
        let started_by = match announce.started_by {
            Some(claim) => vouched(claim, name)?,
            None => Attribution {
                party: Party::Unknown.into(),
                evidence: Evidence::Vouched { by: name.clone() }.into(),
                label: None,
            },
        };
        let (key, run) = self.records.add(NewRow {
            key,
            creator: name.clone(),
            base: announce.flavor,
            contributed: None,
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
            reach: announce.reach.unwrap_or(Reach::OwnerOnly),
            external: Some(announce.external),
            generation,
            state: RunState::Running,
        })?;
        self.begins(key, run, generation);
        self.live.insert(
            key,
            Live {
                status: announce.status.unwrap_or_default(),
                ..Live::default()
            },
        );
        let block = self.records.here(key);
        Ok(Announced::New { block, run })
    }

    pub(super) fn has_room(&self, name: &CreatorName) -> Result<(), Refused> {
        let blocks = self.records.model().blocks();
        let count = blocks
            .filter(|block| block.made_by.creator == *name)
            .count();
        if count < MAX_BLOCKS {
            return Ok(());
        }
        Err(Refused::new(format!("it has {MAX_BLOCKS} blocks already")))
    }

    /// Only its name, status, reach and whose work it does may change. What
    /// is left out stays, and what is to go is named.
    fn announced_again(
        &mut self,
        id: u32,
        key: BlockKey,
        generation: CreatorGeneration,
        announce: Announce,
        name: &CreatorName,
    ) -> Result<Announced, Refused> {
        let block = self.records.here(key);
        if let Some(generation) = self.kept_from(id, key) {
            return Ok(Announced::HeldElsewhere { block, generation });
        }
        let acts_for = announce.acts_for.map(|role| acts_for(role, name));
        let acts_for = acts_for.transpose()?;
        let clear = announce.clear;
        self.records.change(key, |block| {
            if !block.chosen.name {
                if clear.contains(&Clear::Name) {
                    block.name = None;
                }
                block.name = announce.name.or_else(|| block.name.take());
            }
            if !block.chosen.reach {
                if clear.contains(&Clear::Reach) {
                    block.reach = Reach::OwnerOnly;
                }
                block.reach = announce.reach.unwrap_or(block.reach);
            }
            if clear.contains(&Clear::ActsFor) {
                block.acts_for = ActsFor::Unknown.into();
            }
            if let Some(acts_for) = acts_for {
                block.acts_for = acts_for.into();
            }
        })?;
        self.take_back(key, generation)?;
        let live = self.live.entry(key).or_default();
        if clear.contains(&Clear::Status) {
            live.status = Status::default();
        }
        if let Some(status) = announce.status {
            live.status = status;
        }
        let run = self.records.run(key).map_or(RunId::ZERO, |run| run.id);
        let logs = self.logs(key);
        Ok(Announced::Known { block, run, logs })
    }

    /// How far core got in each log of a block, in the creator's own numbers.
    pub(super) fn logs(&self, key: BlockKey) -> BTreeMap<Tag, u64> {
        let live = self.live.get(&key).map(|live| &live.logs);
        let logs = live.into_iter().flatten();
        logs.filter_map(|(name, log)| Some((name.clone(), log.source?)))
            .collect()
    }

    /// Remember that `id` was refused a run, to tell it when that changes.
    pub(super) fn told_held(&mut self, id: u32, key: BlockKey) {
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.waiting_for.insert(key);
        }
    }

    /// Nobody holds a run any more: tell whoever wanted it.
    pub(super) fn release(&mut self, key: BlockKey) {
        let Some(block) = self.records.model().block(key) else {
            return;
        };
        let external = block.external.clone();
        let run = self.records.run(key).map_or(RunId::ZERO, |run| run.id);
        let waiting: Vec<_> = self
            .conns
            .iter_mut()
            .filter_map(|(id, conn)| conn.waiting_for.remove(&key).then_some(*id))
            .collect();
        for id in waiting {
            let released = ToCreator::BlockReleased {
                block: key,
                run,
                external: external.clone(),
            };
            self.say(id, &released);
        }
    }

    pub(super) fn withdraw(&mut self, block: BlockKey, why: &Withdrawn) {
        let run = self.records.run(block).map_or(RunId::ZERO, |run| run.id);
        if let Withdrawn::Ended { outcome } = why {
            self.ended.insert((block, run), known(outcome.clone()));
        } else {
            self.live.remove(&block);
            self.starts.remove(&(block, run));
        }
        if *why == Withdrawn::NotShared {
            self.forget(block);
        }
        self.take_out(block, false, None);
    }

    /// Everything a creator ever said about a block goes, what it asked to be
    /// kept included. Its row is taken out separately.
    pub(super) fn forget(&mut self, block: BlockKey) {
        self.live.remove(&block);
        self.kept.remove(&block);
        self.starts.retain(|(key, _), _| *key != block);
    }

    /// By the creator's own id, whoever held it last and whatever became of
    /// it: what turned private while phux was away leaves no name behind.
    pub(super) fn withdraw_external(
        &mut self,
        id: u32,
        external: &ExternalId,
        why: &Withdrawn,
    ) -> Result<(), Refused> {
        let Some(name) = self.conns.get(&id).map(|conn| conn.name.clone()) else {
            return Ok(());
        };
        let row = self.records.model().external(&name, external);
        let Some(block) = row.map(|row| row.block) else {
            return Ok(());
        };
        if self.kept_from(id, block).is_some() {
            return Err(Refused::new("another registration holds it"));
        }
        let stops = self.records.model().stops();
        let owed: Vec<_> = stops
            .filter(|stop| stop.block == block)
            .map(|stop| stop.run.id)
            .collect();
        for run in owed {
            self.records.drop_stop(block, run);
        }
        if self.records.model().block(block).is_some() {
            self.withdraw(block, why);
        } else if *why == Withdrawn::NotShared {
            self.forget(block);
        }
        Ok(())
    }

    /// Take a block out, with everything bound to it. Every run among them
    /// that is not over gets a stop its creator must answer: `how` for the
    /// one that was named, if it goes on, and an ordinary one for the rest.
    pub(super) fn take_out(&mut self, key: BlockKey, by_a_person: bool, how: Option<Stop>) {
        let model = self.records.model();
        let taken: Vec<_> = model
            .with_bound(key)
            .into_iter()
            .filter_map(|key| model.block(key))
            .filter_map(|block| {
                let run = block.run.as_ref()?;
                let open = is_open(run.state) || run.state == RunState::Lost;
                let named = block.key == key;
                // One that was named and ends by itself needs no stop.
                (open && (!named || how.is_some())).then(|| PendingStop {
                    block: block.key,
                    creator: block.made_by.creator.clone(),
                    run: run.clone(),
                    ends_with: block.facts.ends_with,
                    bound_to: block.bound_to.filter(|_| !named),
                    close: OperationId::from_bytes([0; 16]),
                    since: Stamp(1),
                    force: how == Some(Stop::Now),
                    extra: Extra::new(),
                })
            })
            .collect();
        if let Err(refused) = self.records.remove(key, by_a_person) {
            self.faults.push(format!("taking a block out: {refused}"));
            return;
        }
        for stop in taken {
            self.live.remove(&stop.block);
            self.closed.insert((stop.block, stop.run.id));
            if let Err(refused) = self.records.put_stop(stop) {
                self.faults.push(format!("owing a stop: {refused}"));
            }
        }
        let ids: Vec<_> = self.conns.keys().copied().collect();
        for id in ids {
            self.deliver_stops(id);
        }
    }

    /// Tell a registration what it must end. Each stop goes to whoever holds
    /// the run or follows from who did, and to a creator that starts anew if
    /// nobody does.
    pub(super) fn deliver_stops(&mut self, id: u32) {
        let Some((name, generation, line)) = self
            .conns
            .get(&id)
            .and_then(|conn| Some((conn.name.clone(), conn.generation?, conn.line?)))
        else {
            return;
        };
        let is_up = |line: usize| self.conns.values().any(|conn| conn.line == Some(line));
        let mut due = Vec::new();
        for stop in self.records.model().stops() {
            let of = self.lines_of.get(&(name.clone(), stop.run.generation));
            let theirs = of == Some(&line) || of.is_none_or(|of| !is_up(*of));
            let told = self.told.contains_key(&(stop.block, stop.run.id));
            if stop.creator == name && !told && theirs {
                let bound = stop.bound_to;
                let why = bound.map_or(GoneWhy::Closed, |block| GoneWhy::With { block });
                let how = if stop.force {
                    Stop::Now
                } else {
                    Stop::Ask { within_ms: 1000 }
                };
                due.push((stop.block, stop.run.id, Gone { why, how }));
            }
        }
        for (block, run, gone) in due {
            self.told.insert((block, run), id);
            let at = RunAt {
                block,
                run,
                generation,
            };
            self.say(id, &ToCreator::BlockClosed { at, gone });
        }
    }

    /// The creator said what became of a run whose block is gone.
    pub(super) fn settle_stop(&mut self, id: u32, at: RunAt) -> bool {
        let key = (at.block, at.run);
        let theirs = self.told.get(&key) == Some(&id);
        if theirs {
            self.told.remove(&key);
            self.records.drop_stop(at.block, at.run);
        }
        theirs
    }
}

fn acts_for(role: Role, name: &CreatorName) -> Result<ActsFor, Refused> {
    Ok(match role {
        Role::Unknown => ActsFor::Unknown,
        Role::Shared => ActsFor::Shared,
        Role::One(claim) => ActsFor::One(Box::new(vouched(claim, name)?.into())),
    })
}
