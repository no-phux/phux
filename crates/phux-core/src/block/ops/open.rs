//! Making blocks, and finding the one a creator's own id already names.

use std::collections::BTreeSet;

use super::answer::{Delta, Effect, Opened, Refusal};
use super::work::Work;
use crate::actor::Verb;
use crate::block::ids::{Alias, HostKey};
use crate::block::model::External;
use crate::block::names::CreatorName;
use crate::block::open::{Extra, Kept, Open};
use crate::block::party::{ActsFor, Attribution, Claim, Evidence, Party, Reach, Role};
use crate::block::record::{Block, Chosen, Home};
use crate::block::request::{Filled, NewBlock, Parent, PlaceAt, StartNow};
use crate::block::rule::Record;
use crate::block::run::{CloseTarget, Run, RunState};
use crate::keys::{BlockKey, CreatorGeneration, Revision, RunId, SessionKey};

/// The key a new block gets, and where its last life left off.
struct Identity {
    key: BlockKey,
    last_run: Option<RunId>,
    revision: Revision,
    /// What a person chose for it before.
    reach: Option<Reach>,
    /// It may have been here before.
    back: bool,
}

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
        if let Some(host) = on {
            self.may(Verb::Create, Record::OtherHost(host))?;
        }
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
        if new.key.is_some_and(|chosen| chosen != key) {
            return Err(Refusal::IdTaken(key));
        }
        self.reply.blocks.push(Opened { block: key, alias });
        if new.start != StartNow::AlreadyRunning {
            let creator = new.made_by.creator.clone();
            if let Some(id) = new.external.clone() {
                self.may(Verb::Observe, Record::External { creator, id })?;
            }
            // It would be gone before the caller could use it.
            return self.not_closing(CloseTarget::Block(key));
        }
        self.speaks_for(self.block(key)?)?;
        let generation = self.generation(&new.made_by.creator)?;
        // A row this build does not understand keeps everything but its run,
        // which is a fact.
        if self.understood(&Record::Block(key)).is_ok() {
            let acts_for = self.acts_for(new, key, None)?;
            let mut block = self.block_mut(key)?;
            if !block.chosen.name {
                block.name.clone_from(&new.name);
            }
            if !block.chosen.reach {
                block.reach = new.reach;
            }
            block.acts_for = acts_for;
        }
        self.take_back(key, generation, None)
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
        if new.notices.is_some() {
            self.may(Verb::Organize, Record::Session(session))?;
        }
        let Identity {
            key,
            last_run,
            revision,
            reach,
            back,
        } = self.key_for(new, on)?;
        if let Some(parent) = new.bound_to {
            self.may(Verb::Organize, Record::Block(parent))?;
            self.not_closing(CloseTarget::Block(parent))?;
        }
        let started_by = self.starter(new, filled, on)?;
        let run = self.first_run(new, on, last_run)?;
        let alias = self.take_number()?;
        let block = self.record_of(new, filled, key, session);
        let chosen = chosen(new, reach);
        let block = Block {
            reach: match reach {
                // What the request asks for only counts if it is a choice.
                Some(before)
                    if new.reach != Reach::OwnerOnly || new.start == StartNow::AlreadyRunning =>
                {
                    before
                }
                _ => new.reach,
            },
            chosen: chosen.into(),
            alias,
            revision,
            started_by: started_by.into(),
            acts_for: self.acts_for(new, key, on)?,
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
        if back {
            self.beside.push(Delta::DropTombstone(key));
        }
        self.beside.push(Delta::PutOptions(key, new.options_digest));
        self.write(block);
        self.reply.blocks.push(Opened { block: key, alias });
        Ok(key)
    }

    /// Who a new block counts as started by: the caller, unless it names
    /// another block. That is only its word, and is kept as such.
    fn starter(
        &self,
        new: &NewBlock,
        filled: &Filled,
        on: Option<HostKey>,
    ) -> Result<Attribution, Refusal> {
        let Some(parent) = new.parent else {
            return Ok(filled.started_by.clone());
        };
        if on.is_some() {
            return Err(Refusal::Invalid("a parent is on the same host"));
        }
        let Parent::Block(key) = parent else {
            let evidence = match &self.caller.evidence {
                Evidence::Relayed { by } => Evidence::Relayed { by: *by },
                _ => Evidence::Issued,
            };
            return Ok(Attribution {
                party: Party::Principal(self.caller.actor.principal.clone().into()).into(),
                evidence: evidence.into(),
                label: None,
            });
        };
        self.may(Verb::Organize, Record::Block(key))?;
        self.not_closing(CloseTarget::Block(key))?;
        let block = self.block(key)?;
        if block.home != Home::Here {
            return Err(Refusal::Invalid("a parent is on the same host"));
        }
        let party = Party::Block(self.reference(block)).into();
        if filled.started_by.party == party {
            return Ok(filled.started_by.clone());
        }
        Ok(Attribution {
            party,
            evidence: Evidence::Unconfirmed.into(),
            label: block.name.clone(),
        })
    }

    /// The next number for a block, which is then spent.
    pub(super) fn take_number(&mut self) -> Result<Alias, Refusal> {
        let alias = self.model.next_alias;
        let next = alias.0.checked_add(1).map(Alias);
        self.model.next_alias = next.ok_or(Refusal::Invalid("this host is out of numbers"))?;
        Ok(alias)
    }

    fn record_of(
        &self,
        new: &NewBlock,
        filled: &Filled,
        key: BlockKey,
        session: SessionKey,
    ) -> Block {
        let of_session = || self.model.session(session).map(|one| one.notices.clone());
        let notices = new.notices.map(Open::from).or_else(of_session);
        let notices = notices.unwrap_or_default();
        Block {
            key,
            alias: self.model.next_alias,
            session,
            home: Home::Here,
            borrowed: new.borrow,
            facts: filled.facts.into(),
            made_by: new.made_by.clone().into(),
            name: new.name.clone(),
            tags: BTreeSet::new(),
            notices,
            detached: None,
            bound_to: new.bound_to,
            runs_in: new.runs_in,
            started_by: filled.started_by.clone().into(),
            chosen: Kept::default(),
            acts_for: ActsFor::Unknown.into(),
            reach: new.reach,
            created: self.now,
            on_end: new.on_end,
            run: None,
            external: new.external.clone(),
            needs: BTreeSet::new(),
            revision: Revision::FIRST,
            extra: Extra::new(),
        }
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
        if announces && new.external.is_none() && !self.caller.is_server() {
            return Err(Refusal::Invalid(
                "an announcement needs its creator's own id",
            ));
        }
        Ok(())
    }

    fn is_creator_of(&self, new: &NewBlock) -> bool {
        let creator = self.caller.creator.as_ref();
        self.caller.is_server() || creator.is_some_and(|c| c.name == new.made_by.creator)
    }

    /// The key a new block gets, and where its last life left off.
    ///
    /// An id its creator used before means the same key again. If someone
    /// closed that block, its creator's word that it exists does not reopen
    /// it; anyone asking to open it does.
    fn key_for(&mut self, new: &NewBlock, on: Option<HostKey>) -> Result<Identity, Refusal> {
        let id = new.external.clone().filter(|_| on.is_none());
        let known = id
            .as_ref()
            .and_then(|id| self.model.external(&new.made_by.creator, id));
        let known = known.cloned();
        let key = match (new.key, &known) {
            (Some(key), Some(known)) if key != known.block => {
                return Err(Refusal::IdTaken(known.block));
            }
            (Some(key), _) => key,
            (None, Some(known)) => known.block,
            (None, None) => BlockKey::from_bytes(self.fresh_key()?),
        };
        if self.model.block(key).is_some() {
            return Err(Refusal::AlreadyHere(key));
        }
        // A creator's id here names this key for good, so it can be neither
        // another host's block nor one with another id.
        let own = id
            .as_ref()
            .map(|id| (new.made_by.creator.clone(), id.clone()));
        if self.model.claims_on(key).any(|claim| Some(claim) != own) {
            return Err(Refusal::Invalid("that key is another block of this host"));
        }
        if on.is_some_and(|host| self.model.owed.contains_key(&(host, key))) {
            return Err(Refusal::CloseOwed(key));
        }
        let closed = known.as_ref().and_then(|known| known.closed);
        if let Some(at) = closed.filter(|_| new.start == StartNow::AlreadyRunning) {
            return Err(Refusal::ClosedHere { block: key, at });
        }
        let gone = known.as_ref();
        let last_run = gone.and_then(|known| known.last_run);
        let last_revision = gone.and_then(|known| known.last_revision);
        let reach = gone.and_then(|known| known.reach);
        let back = new.key.is_some() || gone.is_some();
        if let Some(id) = id {
            let creator = new.made_by.creator.clone();
            let external = known.map_or(
                External {
                    creator,
                    id,
                    block: key,
                    closed: None,
                    last_run: None,
                    last_revision: None,
                    left: None,
                    unshared: false,
                    reach: None,
                    given: new.key.is_some(),
                    extra: Extra::new(),
                },
                |known| External {
                    closed: None,
                    left: None,
                    unshared: false,
                    given: known.given || new.key.is_some(),
                    ..known
                },
            );
            self.write(external);
        }
        Ok(Identity {
            key,
            // A run that was never confirmed over still has its number.
            last_run: last_run.max(self.last_stop(key)),
            revision: last_revision.map_or(Revision::FIRST, Revision::next),
            reach,
            back,
        })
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
            self.generation(&new.made_by.creator)?
        };
        let id = last_run.map_or(RunId::FIRST, RunId::next);
        Ok(Some(self.new_run(id, generation, state)))
    }

    /// The registration a run is given to: the one that is calling, if it is
    /// the creator's own, else its newest.
    pub(super) fn generation(&self, creator: &CreatorName) -> Result<CreatorGeneration, Refusal> {
        let caller = self.caller.creator.as_ref();
        if let Some(caller) = caller.filter(|caller| caller.name == *creator) {
            return Ok(caller.generation);
        }
        let live = self.given.creators.get(creator);
        let newest = live.and_then(|live| live.last().copied());
        newest.ok_or_else(|| Refusal::CreatorAway(creator.clone()))
    }

    /// Whose work a new block does. A caller may name itself, whoever it
    /// acts for, or a block it started; what is stored is what phux knows of
    /// that party, not what the caller wrote. A creator speaks for its own
    /// blocks on this host.
    fn acts_for(
        &self,
        new: &NewBlock,
        key: BlockKey,
        on: Option<HostKey>,
    ) -> Result<Open<ActsFor>, Refusal> {
        let own = self.caller.attribution();
        let behind = self.caller.acts_for(&self.model);
        let Some(role) = &new.acts_for else {
            let mut known = behind.into_iter().chain([own]);
            let fits = known.find(|who| !self.leads_to(who, key));
            let role = fits.map_or(ActsFor::Unknown, |who| ActsFor::One(Box::new(who.into())));
            return Ok(role.into());
        };
        if on.is_none() && self.is_creator_of(new) {
            return Ok(vouched(role, &new.made_by.creator)?.into());
        }
        let claim = match role {
            Role::Unknown => return Ok(ActsFor::Unknown.into()),
            Role::Shared => {
                return Err(Refusal::Invalid("only a creator says a block is shared"));
            }
            Role::One(claim) => claim,
        };
        let who = [Some(own.clone()), behind].into_iter().flatten();
        let mut who = who.filter(|who| who.party.known() == Some(&claim.party));
        let who = who.next().or_else(|| self.started_by(&own, claim));
        let who = who.ok_or(Refusal::Invalid("the caller does not act for that party"))?;
        Ok(ActsFor::One(Box::new(who.into())).into())
    }

    /// Whether work done for `who` would come back round to `key`.
    fn leads_to(&self, who: &Attribution, key: BlockKey) -> bool {
        let Open::Known(Party::Block(block)) = &who.party else {
            return false;
        };
        if block.block == key {
            return true;
        }
        let first = self.model.local(*block);
        first.is_some_and(|first| {
            let mut chain = self.model.chain(first, |b| self.model.acts_for_block(b));
            // The block itself is gone or not made yet, so the walk can only
            // name it.
            chain.any(|b| match &b.acts_for {
                Open::Known(ActsFor::One(who)) => {
                    matches!(&who.party, Open::Known(Party::Block(b)) if b.block == key)
                }
                _ => false,
            })
        })
    }

    /// The block `who` names, if the caller started it.
    fn started_by(&self, caller: &Attribution, who: &Claim) -> Option<Attribution> {
        let Party::Block(block) = &who.party else {
            return None;
        };
        let block = self.model.block(self.model.local(*block)?)?;
        (block.started_by.party == caller.party).then(|| Attribution {
            party: who.party.clone().into(),
            evidence: Evidence::Issued.into(),
            label: block.name.clone(),
        })
    }
}

/// What someone other than its creator decided about a new block.
///
/// Its name, if the request gives one. Its reach only if it is kept to the
/// owner: the other one is what every block has that nobody thought about. A
/// choice made before the block left still counts. Its creator, announcing it,
/// only suggests both.
fn chosen(new: &NewBlock, before: Option<Reach>) -> Chosen {
    let decided = !matches!(new.start, StartNow::AlreadyRunning);
    Chosen {
        name: decided && new.name.is_some(),
        reach: before.is_some() || (decided && new.reach == Reach::OwnerOnly),
    }
}

/// `role` as `creator` says it, marked as only that.
pub(super) fn vouched(role: &Role, creator: &CreatorName) -> Result<ActsFor, Refusal> {
    let claim = match role {
        Role::Unknown => return Ok(ActsFor::Unknown),
        Role::Shared => return Ok(ActsFor::Shared),
        Role::One(claim) => claim,
    };
    let elsewhere =
        matches!(&claim.party, Party::Outside { creator: other, .. } if other != creator);
    if elsewhere {
        return Err(Refusal::Invalid("a creator names only people of its own"));
    }
    let evidence = Evidence::Vouched {
        by: creator.clone(),
    };
    let who = Attribution {
        party: claim.party.clone().into(),
        evidence: evidence.into(),
        label: claim.label.clone(),
    };
    Ok(ActsFor::One(Box::new(who.into())))
}
