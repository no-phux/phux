//! Making blocks, and finding the one a creator's own id already names.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::answer::{Effect, Opened, Refusal};
use super::work::Work;
use crate::actor::Verb;
use crate::block::ids::{Alias, HostKey};
use crate::block::model::External;
use crate::block::open::{Extra, Open};
use crate::block::party::{ActsFor, Attribution, Evidence, Party};
use crate::block::record::{Block, Home};
use crate::block::request::{Filled, NewBlock, PlaceAt, StartNow};
use crate::block::rule::Record;
use crate::block::run::{CloseTarget, Run, RunState};
use crate::keys::{BlockKey, CreatorGeneration, Revision, RunId, SessionKey};

impl Work<'_> {
    /// Open a block. One its creator's id already names here is answered
    /// with that block, wherever it is, and never opened twice.
    pub(super) fn open(
        &mut self,
        new: &NewBlock,
        at: &PlaceAt,
        on: Option<HostKey>,
    ) -> Result<(), Refusal> {
        if let Some(key) = self.already_open(new, on) {
            return self.open_again(new, key);
        }
        let (session, _) = self.target(at)?;
        self.may(Verb::Create, Record::Session(session))?;
        let key = self.make_block(new, session, on)?;
        self.put(key, at)?;
        self.reply.made = true;
        Ok(())
    }

    fn already_open(&self, new: &NewBlock, on: Option<HostKey>) -> Option<BlockKey> {
        let id = new.external.as_ref().filter(|_| on.is_none())?;
        let known = self.model.external(&new.made_by.creator, id)?;
        self.model.block(known.block).map(|block| block.key)
    }

    /// A block that is open was asked for again. From its creator that is an
    /// announcement: it updates what the creator may, and takes the run
    /// back. From anyone else it changes nothing.
    fn open_again(&mut self, new: &NewBlock, key: BlockKey) -> Result<(), Refusal> {
        let alias = self.block(key)?.alias;
        self.reply.blocks.push(Opened { block: key, alias });
        if new.start != StartNow::AlreadyRunning {
            // It would be gone before the caller could use it.
            return self.not_closing(CloseTarget::Block(key));
        }
        self.speaks_for(self.block(key)?)?;
        let acts_for = self.acts_for(new)?;
        let generation = self.generation(new)?;
        let block = self.block_mut(key)?;
        block.name.clone_from(&new.name);
        block.acts_for = acts_for;
        block.reach = new.reach;
        self.take_back(key, generation)
    }

    /// Make a block's record, not yet placed: the caller puts it in a tab or
    /// says why it is in none.
    pub(super) fn make_block(
        &mut self,
        new: &NewBlock,
        session: SessionKey,
        on: Option<HostKey>,
    ) -> Result<BlockKey, Refusal> {
        let missing = Refusal::Invalid("the server described another request");
        let filled = self.filled.next().ok_or(missing)?;
        self.check_new(new, on)?;
        let (key, last_run) = self.key_for(new, on)?;
        if let Some(parent) = new.bound_to {
            self.not_closing(CloseTarget::Block(parent))?;
        }
        let run = self.first_run(new, on, last_run)?;
        let alias = self.model.next_alias;
        let next = alias.0.checked_add(1).map(Alias);
        self.model.next_alias = next.ok_or(Refusal::Invalid("this host is out of numbers"))?;
        let block = self.record_of(new, filled, key, session)?;
        let block = Block {
            alias,
            home: on.map_or(Home::Here, Home::On),
            run: run.map(Into::into),
            ..block
        };
        if new.start == StartNow::Yes
            && let Some(run) = &block.run
        {
            self.effects.push(Effect::Start {
                block: self.reference(&block),
                run: run.id,
                generation: run.generation,
            });
        }
        self.model.blocks.insert(key, Arc::new(block));
        self.reply.blocks.push(Opened { block: key, alias });
        Ok(key)
    }

    fn record_of(
        &self,
        new: &NewBlock,
        filled: &Filled,
        key: BlockKey,
        session: SessionKey,
    ) -> Result<Block, Refusal> {
        Ok(Block {
            key,
            alias: self.model.next_alias,
            session,
            home: Home::Here,
            borrowed: new.borrow,
            facts: filled.facts.into(),
            made_by: new.made_by.clone().into(),
            name: new.name.clone(),
            detached: None,
            bound_to: new.bound_to,
            runs_in: new.runs_in,
            started_by: filled.started_by.clone().into(),
            acts_for: self.acts_for(new)?,
            reach: new.reach,
            created: self.now,
            on_end: new.on_end,
            run: None,
            external: new.external.clone(),
            needs: BTreeSet::new(),
            revision: Revision::FIRST,
            extra: Extra::new(),
        })
    }

    fn check_new(&self, new: &NewBlock, on: Option<HostKey>) -> Result<(), Refusal> {
        if on == Some(self.model.host) {
            return Err(Refusal::Invalid("leave the host out for this one"));
        }
        if new.borrow && (on.is_none() || new.key.is_none()) {
            return Err(Refusal::Invalid(
                "only another host's block can be borrowed",
            ));
        }
        let relayed = matches!(self.caller.evidence, Evidence::Relayed { .. });
        if new.key.is_some() && on.is_none() && !relayed && !self.caller.is_server() {
            return Err(Refusal::Invalid("only another host chooses a key"));
        }
        let announces = new.start == StartNow::AlreadyRunning;
        let owner = self.caller.is_server() || (on.is_none() && self.is_creator_of(new));
        if announces && !owner {
            return Err(Refusal::NotTheOwner);
        }
        Ok(())
    }

    fn is_creator_of(&self, new: &NewBlock) -> bool {
        let creator = self.caller.creator.as_ref();
        self.caller.is_server() || creator.is_some_and(|c| c.name == new.made_by.creator)
    }

    /// The key a new block gets, and the last run that key had.
    ///
    /// An id its creator used before means the same key again. If someone
    /// closed that block, its creator's word that it exists does not reopen
    /// it; anyone asking to open it does.
    fn key_for(
        &mut self,
        new: &NewBlock,
        on: Option<HostKey>,
    ) -> Result<(BlockKey, Option<RunId>), Refusal> {
        let id = new.external.clone().filter(|_| on.is_none());
        let known = id
            .as_ref()
            .and_then(|id| self.model.external(&new.made_by.creator, id));
        let known = known.cloned();
        let key = match (new.key, &known) {
            (Some(key), Some(known)) if key != known.block => {
                return Err(Refusal::AlreadyHere(known.block));
            }
            (Some(key), _) => key,
            (None, Some(known)) => known.block,
            (None, None) => BlockKey::from_bytes(self.fresh_key()?),
        };
        if self.model.block(key).is_some() {
            return Err(Refusal::AlreadyHere(key));
        }
        if on.is_some_and(|host| self.model.owed.contains_key(&(host, key))) {
            return Err(Refusal::CloseOwed(key));
        }
        let closed = known.as_ref().and_then(|known| known.closed);
        if let Some(at) = closed.filter(|_| new.start == StartNow::AlreadyRunning) {
            return Err(Refusal::ClosedHere { block: key, at });
        }
        let last_run = known.as_ref().and_then(|known| known.last_run);
        if let Some(id) = id {
            let creator = new.made_by.creator.clone();
            let name = (creator.clone(), id.clone());
            let external = known.map_or(
                External {
                    creator,
                    id,
                    block: key,
                    closed: None,
                    last_run: None,
                    extra: Extra::new(),
                },
                |known| External {
                    closed: None,
                    ..known
                },
            );
            self.model.externals.insert(name, Arc::new(external));
        }
        Ok((key, last_run))
    }

    /// The run a new block starts with, if it starts.
    fn first_run(
        &self,
        new: &NewBlock,
        on: Option<HostKey>,
        last_run: Option<RunId>,
    ) -> Result<Option<Run>, Refusal> {
        let state = match new.start {
            _ if new.borrow => return Ok(None),
            StartNow::Later => return Ok(None),
            StartNow::Yes => RunState::Starting,
            StartNow::AlreadyRunning => RunState::Running,
        };
        // Another host numbers its creators itself.
        let generation = if on.is_some() {
            CreatorGeneration::ZERO
        } else {
            self.generation(new)?
        };
        let id = last_run.map_or(RunId::FIRST, RunId::next);
        Ok(Some(self.new_run(id, generation, state)))
    }

    fn generation(&self, new: &NewBlock) -> Result<CreatorGeneration, Refusal> {
        let creator = &new.made_by.creator;
        let generation = self.given.creators.get(creator).copied();
        generation.ok_or_else(|| Refusal::CreatorAway(creator.clone()))
    }

    /// Whose work a new block does. A caller may name itself, whoever it
    /// acts for, or a block it started; what is stored is what phux knows of
    /// that party, not what the caller wrote. A creator speaks for its own
    /// blocks.
    pub(super) fn acts_for(&self, new: &NewBlock) -> Result<Open<ActsFor>, Refusal> {
        let own = self.caller.attribution();
        let behind = self.caller.acts_for(&self.model);
        let creator = self.is_creator_of(new);
        let who = match &new.acts_for {
            None => behind.unwrap_or(own),
            Some(ActsFor::Unknown) => return Ok(ActsFor::Unknown.into()),
            Some(ActsFor::Shared) if creator => return Ok(ActsFor::Shared.into()),
            Some(ActsFor::Shared) => {
                return Err(Refusal::Invalid("only a creator says a block is shared"));
            }
            Some(ActsFor::One(who)) if self.caller.is_server() => who.known.clone(),
            Some(ActsFor::One(who)) if creator => self.vouched(who),
            Some(ActsFor::One(who)) if who.party == own.party => own,
            Some(ActsFor::One(who)) => behind
                .filter(|behind| behind.party == who.party)
                .or_else(|| self.started_by(&own, who))
                .ok_or(Refusal::Invalid("the caller does not act for that party"))?,
        };
        Ok(ActsFor::One(who.into()).into())
    }

    /// `who` as its creator says, marked as only that.
    pub(super) fn vouched(&self, who: &Attribution) -> Attribution {
        let by = self.caller.creator.as_ref().map(|by| by.name.clone());
        let evidence = by.map_or(Evidence::Unconfirmed, |by| Evidence::Vouched { by });
        Attribution {
            party: who.party.clone(),
            evidence: evidence.into(),
            label: who.label.clone(),
        }
    }

    /// The block `who` names, if the caller started it.
    fn started_by(&self, caller: &Attribution, who: &Attribution) -> Option<Attribution> {
        let Some(Party::Block(block)) = who.party.known() else {
            return None;
        };
        let block = self.model.block(self.model.local(*block)?)?;
        (block.started_by.party == caller.party).then(|| Attribution {
            party: who.party.clone(),
            evidence: Evidence::Issued.into(),
            label: block.name.clone(),
        })
    }
}
