//! Things that already existed at their creator, and taking them back.

use bytes::Bytes;
use phux_core::block::{
    ActsFor, Attribution, Block, BlockKey, Caller, Claim, CreatorName, Evidence, ExternalId, Facts,
    Filled, FlavorRef, NewBlock, OnEnd, Op, Opaque, Open, OutsideKind, Party, PlaceAt, Reach,
    Refusal, Role, StartNow, Why,
};
use phux_core::{SessionKey, Stamp};
use phux_resource::creator::{
    Announce, Announced, Answered, Clear, Refused, RunAt, Status, ToCreator, Withdrawn, vouched,
};
use sha2::{Digest as _, Sha256};

use super::registry::{ConnId, Failed, Registry, creator, is_open};
use super::{Around, Beside, Keep};

impl<K: Keep, A: Around> Registry<K, A> {
    pub(super) fn announce(
        &mut self,
        id: ConnId,
        announce: &Announce,
        now: Stamp,
    ) -> Result<(), Failed> {
        let name = self.conns.get(&id).map(|conn| conn.name.clone());
        let row = name.and_then(|name| self.model.external(&name, &announce.external));
        let block = row.map(|row| row.block);
        let was_held = self.holds(id, announce).is_some();
        let announced = self.answering(block, |this| this.announced(id, announce, now));
        let answer = match announced {
            Err(Failed::Store(why)) => return Err(Failed::Store(why)),
            Err(failed) => Err(Refused::new(failed.to_string())),
            Ok(answer) => Ok(answer),
        };
        let external = announce.external.clone();
        let answer = Answered::from(answer);
        self.say(id, ToCreator::BlockAnnounced { external, answer });
        if let Some(at) = self.holds(id, announce).filter(|_| !was_held) {
            self.around.news(super::News::Resumed(at));
        }
        if let Some(block) = block {
            self.answered(block);
        }
        Ok(())
    }

    /// The run of what is announced, if this registration has it.
    fn holds(&self, id: ConnId, announce: &Announce) -> Option<RunAt> {
        let conn = self.conns.get(&id)?;
        let generation = conn.registered.as_ref()?.generation;
        let block = self.model.external(&conn.name, &announce.external)?.block;
        let run = self.model.block(block)?.run.as_ref()?;
        let is_held = run.generation == generation
            && is_open(run.state)
            && run.state != phux_core::block::RunState::Starting;
        let run = run.id;
        is_held.then_some(RunAt {
            block,
            run,
            generation,
        })
    }

    fn announced(
        &mut self,
        id: ConnId,
        announce: &Announce,
        now: Stamp,
    ) -> Result<Announced, Failed> {
        announce.check()?;
        let conn = self.conns.get(&id);
        let known = conn.and_then(|conn| Some((conn.name.clone(), conn.registered.as_ref()?)));
        let (name, at) = known.ok_or_else(|| Failed::Not("it is not registered".to_owned()))?;
        let flavor = at.declaration.flavor(&announce.flavor);
        let facts = flavor.map(|flavor| Facts {
            can_run_again: false,
            ..flavor.facts
        });
        let facts = facts.ok_or_else(|| Failed::Not("the flavor is not declared".to_owned()))?;
        let again = announce.again.clone().map(|by| vouched(by, &name));
        let again = again.transpose()?.filter(is_said_to_be_a_person);
        let row = self.model.external(&name, &announce.external).cloned();
        let key = row.as_ref().map(|row| row.block);
        if let Some(key) = key.filter(|key| self.model.block(*key).is_some()) {
            return self.announced_again(id, key, announce, &name, now);
        }
        let started_by = match &announce.started_by {
            Some(claim) => vouched(claim.clone(), &name)?,
            None => Attribution {
                party: Party::Unknown.into(),
                evidence: Evidence::Vouched { by: name.clone() }.into(),
                label: None,
            },
        };
        self.may_tie(id, (announce.bound_to, announce.runs_in))?;
        self.check_room(&name, 1)?;
        if let Some(row) = &row
            && let Some(closed) = row.closed
        {
            if again.is_none() {
                let block = self.here(row.block);
                return Ok(Announced::ClosedHere { block, closed });
            }
            self.reopen(&name, announce, facts, &started_by, now)?;
            return self.announced_again(id, row.block, announce, &name, now);
        }
        if row.is_none() {
            self.check_ids(&name)?;
        }
        let new = NewBlock {
            name: announce.name.clone(),
            reach: announce.reach.unwrap_or(Reach::OwnerOnly),
            acts_for: Some(announce.acts_for.clone().unwrap_or_default()),
            bound_to: announce.bound_to,
            runs_in: announce.runs_in,
            ..new_block(&name, announce)
        };
        let key = self.open(id, &name, new, &started_by, facts, announce, now)?;
        self.set_status(key, announce);
        let run = self.model.block(key).and_then(|block| block.run.as_ref());
        let run = run.ok_or_else(|| Failed::Not("it did not begin".to_owned()))?;
        let run = run.id;
        let block = self.here(key);
        Ok(Announced::New { block, run })
    }

    #[expect(clippy::too_many_arguments, reason = "one request, spelled out")]
    fn open(
        &mut self,
        id: ConnId,
        name: &CreatorName,
        new: NewBlock,
        started_by: &Attribution,
        facts: Facts,
        announce: &Announce,
        now: Stamp,
    ) -> Result<BlockKey, Failed> {
        let generation = self.registration(id).map(|at| at.generation);
        let generation = generation.unwrap_or_default();
        let filled = Filled {
            facts,
            started_by: started_by.clone(),
        };
        let op = Op::Open {
            block: Box::new(new),
            at: self.wish(announce),
            on: None,
        };
        let speaker = creator(name, generation);
        let opened = self.change_with_no_options(&speaker, op, &filled, now)?;
        opened.ok_or_else(|| Failed::Not("it was not opened".to_owned()))
    }

    /// Announced things have no options: nothing here ever starts them.
    fn change_with_no_options(
        &mut self,
        speaker: &Caller,
        op: Op,
        filled: &Filled,
        now: Stamp,
    ) -> Result<Option<BlockKey>, Failed> {
        let filled = std::slice::from_ref(filled);
        let applied = self.change_beside(speaker, op, filled, now, |applied| {
            let blocks = applied.reply.blocks.iter();
            let empty = blocks.map(|opened| (opened.block, no_options()));
            Beside {
                options: empty.collect(),
                ..Beside::default()
            }
        })?;
        Ok(applied.reply.blocks.first().map(|opened| opened.block))
    }

    /// Someone asked for what was closed here. Core lets a creator's word
    /// reopen nothing, so the server makes the block for that person, and the
    /// announcement then finds it.
    fn reopen(
        &mut self,
        name: &CreatorName,
        announce: &Announce,
        facts: Facts,
        started_by: &Attribution,
        now: Stamp,
    ) -> Result<(), Failed> {
        let new = NewBlock {
            start: StartNow::Later,
            ..new_block(name, announce)
        };
        let op = Op::Open {
            block: Box::new(new),
            at: self.wish(announce),
            on: None,
        };
        let filled = Filled {
            facts,
            started_by: started_by.clone(),
        };
        self.change_with_no_options(&Caller::server(), op, &filled, now)?;
        Ok(())
    }

    /// It has a block. What is said changes, what is left out stays, and what
    /// is to go is named.
    fn announced_again(
        &mut self,
        id: ConnId,
        key: BlockKey,
        announce: &Announce,
        name: &CreatorName,
        now: Stamp,
    ) -> Result<Announced, Failed> {
        let here = self.here(key);
        if let Some(generation) = self.kept_from(id, key, now)? {
            let block = here;
            return Ok(Announced::HeldElsewhere { block, generation });
        }
        let generation = self.registration(id).map(|at| at.generation);
        let generation = generation.unwrap_or_default();
        let gone = || Failed::Not("its block is gone".to_owned());
        let block = self.model.block(key).ok_or_else(gone)?;
        let clears = |what| announce.clear.contains(&what);
        let said_name = announce.name.clone();
        let wanted = NewBlock {
            name: said_name.or_else(|| block.name.clone().filter(|_| !clears(Clear::Name))),
            reach: match announce.reach {
                Some(reach) => reach,
                None if clears(Clear::Reach) => Reach::OwnerOnly,
                None => block.reach,
            },
            acts_for: Some(whose_work(block, announce)?),
            ..new_block(name, announce)
        };
        let is_held = self.holds(id, announce).is_some();
        let is_same = (block.chosen.name || block.name == wanted.name)
            && (block.chosen.reach || block.reach == wanted.reach)
            && role_of(&block.acts_for).as_ref() == wanted.acts_for.as_ref();
        // Saying the same again changes no record.
        if !(is_held && is_same) {
            let filled = Filled {
                facts: block.facts.known,
                started_by: block.started_by.known.clone(),
            };
            let op = Op::Open {
                block: Box::new(wanted),
                at: self.wish(announce),
                on: None,
            };
            let speaker = creator(name, generation);
            self.change_with_no_options(&speaker, op, &filled, now)?;
        }
        self.set_status(key, announce);
        let run = self.model.block(key).and_then(|block| block.run.as_ref());
        let run = run.ok_or_else(gone)?.id;
        Ok(Announced::Known {
            block: here,
            run,
            logs: self.around.logs(key, run),
        })
    }

    fn set_status(&mut self, key: BlockKey, announce: &Announce) {
        let live = self.live.entry(key).or_default();
        let status = match &announce.status {
            Some(said) => said.clone(),
            None if announce.clear.contains(&Clear::Status) => Status::default(),
            None => return,
        };
        if live.says(&status) {
            self.around.news(super::News::Live(key));
        }
    }

    /// The session it would like to be in, or the intake.
    fn wish(&self, announce: &Announce) -> PlaceAt {
        let wish = announce.session.as_deref();
        let found =
            wish.and_then(|wish| self.model.sessions().find(|session| session.name == wish));
        let session = found.map_or_else(|| self.model.intake(), |session| session.key);
        detached(session)
    }

    // ---- taking back ---------------------------------------------------------

    /// By the run it holds.
    pub(super) fn withdraw(
        &mut self,
        id: ConnId,
        at: RunAt,
        why: &Withdrawn,
        now: Stamp,
    ) -> Result<(), Failed> {
        let is_told = self.is_told(id, at);
        if !is_told {
            self.about(id, at)?;
        }
        let taken = self.take_out(at.block, why, now);
        match taken {
            // Something phux asked for has no id of its own, so there is
            // nothing to come back. It ended as far as anyone will know.
            Err(Failed::Refused(Refusal::NotFound(_))) if is_told => {
                let outcome = match why {
                    Withdrawn::Ended { outcome } => super::take::known(outcome),
                    _ => phux_core::block::Outcome::Unobserved,
                };
                self.settle_stop(at, Some(outcome), now)?;
                self.forget_if_private(at.block, why);
                Ok(())
            }
            other => other,
        }
    }

    /// By the creator's own id, whoever held its run last and whatever became
    /// of it: what turned private while phux was away leaves no name behind.
    pub(super) fn withdraw_external(
        &mut self,
        id: ConnId,
        external: &ExternalId,
        why: &Withdrawn,
        now: Stamp,
    ) -> Result<(), Failed> {
        let Some(name) = self.conns.get(&id).map(|conn| conn.name.clone()) else {
            return Ok(());
        };
        let Some(row) = self.model.external(&name, external) else {
            return Ok(());
        };
        let block = row.block;
        if self.kept_from(id, block, now)?.is_some() {
            let why = "another registration holds it";
            return Err(Failed::Not(why.to_owned()));
        }
        self.take_out(block, why, now)
    }

    /// Take a block out of the records, or what is left of one that is gone.
    /// The registry has checked whose it is.
    fn take_out(&mut self, block: BlockKey, why: &Withdrawn, now: Stamp) -> Result<(), Failed> {
        let is_here = self.model.block(block).is_some();
        let mut stops = self.model.stops();
        let is_stopping = stops.any(|stop| stop.block == block);
        drop(stops);
        if !is_here && !is_stopping && *why != Withdrawn::NotShared {
            return Ok(());
        }
        let name = self.model.block(block).and_then(|block| block.name.clone());
        let mut beside = Beside::default();
        if *why == Withdrawn::NotShared {
            beside.forget.insert(block, name);
        }
        let op = Op::Withdraw {
            block,
            why: why.clone(),
        };
        self.change(&Caller::server(), op, &[], beside, now)?;
        Ok(())
    }

    fn forget_if_private(&mut self, block: BlockKey, why: &Withdrawn) {
        if *why == Withdrawn::NotShared {
            self.live.remove(&block);
            self.around.news(super::News::Forget(block));
        }
    }
}

const fn detached(session: SessionKey) -> PlaceAt {
    PlaceAt::Detached {
        session,
        why: Why::NotPlaced,
    }
}

fn no_options() -> Opaque {
    Opaque {
        format: "".into(),
        bytes: Bytes::new(),
    }
}

/// What every announcement of the same thing has in common.
fn new_block(name: &CreatorName, announce: &Announce) -> NewBlock {
    NewBlock {
        key: None,
        made_by: FlavorRef {
            creator: name.clone(),
            flavor: announce.flavor.clone(),
            from: None,
            base: None,
        },
        name: None,
        options_digest: Sha256::digest([]).into(),
        on_end: OnEnd::Remove,
        bound_to: None,
        runs_in: None,
        acts_for: Some(Role::Unknown),
        parent: None,
        reach: Reach::OwnerOnly,
        external: Some(announce.external.clone()),
        borrow: false,
        start: StartNow::AlreadyRunning,
        notices: None,
    }
}

/// Whose work a record says a block does, as a creator would say it. `None`
/// for a word only a newer build knows.
fn role_of(acts_for: &Open<ActsFor>) -> Option<Role> {
    Some(match acts_for.known()? {
        ActsFor::Unknown => Role::Unknown,
        ActsFor::Shared => Role::Shared,
        ActsFor::One(who) => Role::One(Claim {
            party: who.party.known()?.clone(),
            label: who.label.clone(),
        }),
    })
}

/// Whether `who` is a person in the words of the creator that names them.
fn is_said_to_be_a_person(who: &Attribution) -> bool {
    match who.party.known() {
        Some(Party::Outside { kind, .. }) => kind.known() == Some(&OutsideKind::Person),
        Some(Party::Principal(_)) => true,
        _ => false,
    }
}

/// Whose work it does once this announcement is taken.
fn whose_work(block: &Block, announce: &Announce) -> Result<Role, Failed> {
    if let Some(role) = &announce.acts_for {
        return Ok(role.clone());
    }
    if announce.clear.contains(&Clear::ActsFor) {
        return Ok(Role::Unknown);
    }
    // Core takes the whole word or none, and this is one only a newer
    // phux knows.
    role_of(&block.acts_for).ok_or_else(|| {
        let why = "a newer phux wrote whose work it does; say it, or clear it";
        Failed::Not(why.to_owned())
    })
}
