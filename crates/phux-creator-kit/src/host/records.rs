//! What the host has stored, held to the model's rules on every change.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    ActsFor, Attribution, Block, BlockKey, BlockRef, Chosen, CreatorGeneration, CreatorName,
    Detached, External, ExternalId, Extra, Facts, FlavorName, FlavorRef, Home, HostKey, LayoutNode,
    Model, OnEnd, Outcome, PendingStop, Reach, Rows, Run, RunId, RunState, Tab, TabKey, Why,
    read_row, write_row,
};
use phux_core::{FreshKeys, InstanceId, Revision, SequentialKeys, SessionKey, Stamp};
use phux_resource::creator::{Contributed, Refused};

/// A block to record.
pub(super) struct NewRow {
    pub(super) key: Option<BlockKey>,
    pub(super) creator: CreatorName,
    /// The declared flavor.
    pub(super) base: FlavorName,
    /// The plugin's flavor that stands on it.
    pub(super) contributed: Option<Contributed>,
    pub(super) facts: Facts,
    pub(super) name: Option<String>,
    pub(super) session: Option<String>,
    pub(super) bound_to: Option<BlockKey>,
    pub(super) runs_in: Option<BlockRef>,
    pub(super) started_by: Attribution,
    pub(super) acts_for: ActsFor,
    pub(super) reach: Reach,
    pub(super) external: Option<ExternalId>,
    pub(super) generation: CreatorGeneration,
    pub(super) state: RunState,
}

/// Everything that outlives the host's process, as text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stored {
    /// One row for each session.
    pub sessions: Vec<String>,
    /// One row for each tab.
    pub tabs: Vec<String>,
    /// One row for each block.
    pub blocks: Vec<String>,
    /// One row for each id a creator ever used.
    pub externals: Vec<String>,
    /// One row for each run that must still end.
    pub stops: Vec<String>,
}

pub(super) struct Records {
    model: Model,
    keys: SequentialKeys,
    clock: u64,
    pub(super) server: InstanceId,
    pub(super) generations: BTreeMap<CreatorName, CreatorGeneration>,
}

impl Records {
    pub(super) fn new() -> Self {
        let mut keys = SequentialKeys::new(*b"creators");
        let host = HostKey::from_bytes(keys.fresh());
        let intake = SessionKey::from_bytes(keys.fresh());
        Self {
            model: Model::new(host, intake, Stamp(1)),
            server: InstanceId::from_bytes(keys.fresh()),
            keys,
            clock: 1,
            generations: BTreeMap::new(),
        }
    }

    /// Remember a run that must end though its block is gone, or that it has.
    pub(super) fn put_stop(&mut self, stop: PendingStop) -> Result<(), Refused> {
        self.edit(|rows| rows.stops.push(stop))
    }

    pub(super) fn drop_stop(&mut self, block: BlockKey, run: RunId) {
        let dropped = self.edit(|rows| {
            rows.stops
                .retain(|stop| (stop.block, stop.run.id) != (block, run));
        });
        debug_assert!(dropped.is_ok(), "fewer stops break no rule");
    }

    pub(super) fn stop(&self, block: BlockKey, run: RunId) -> Option<&PendingStop> {
        let mut stops = self.model.stops();
        stops.find(|stop| (stop.block, stop.run.id) == (block, run))
    }

    pub(super) const fn model(&self) -> &Model {
        &self.model
    }

    pub(super) const fn now(&mut self) -> Stamp {
        self.clock += 1;
        Stamp(self.clock)
    }

    pub(super) fn fresh(&mut self) -> [u8; 16] {
        self.keys.fresh()
    }

    pub(super) const fn here(&self, block: BlockKey) -> BlockRef {
        BlockRef {
            host: self.model.host(),
            block,
        }
    }

    /// Change the rows, or nothing if a rule would break.
    fn edit(&mut self, change: impl FnOnce(&mut Rows)) -> Result<(), Refused> {
        let mut rows = self.model.clone().into_rows();
        change(&mut rows);
        self.model = Model::load(rows).map_err(|broken| Refused::new(format!("{broken:?}")))?;
        Ok(())
    }

    /// Change one block.
    pub(super) fn change(
        &mut self,
        key: BlockKey,
        change: impl FnOnce(&mut Block),
    ) -> Result<(), Refused> {
        self.edit(|rows| {
            if let Some(block) = rows.blocks.iter_mut().find(|block| block.key == key) {
                change(block);
                block.revision = block.revision.next();
            }
        })
    }

    pub(super) fn run(&self, key: BlockKey) -> Option<&Run> {
        Some(&self.model.block(key)?.run.as_ref()?.known)
    }

    pub(super) fn set_run(
        &mut self,
        key: BlockKey,
        change: impl FnOnce(&mut Run),
    ) -> Result<(), Refused> {
        self.change(key, |block| {
            if let Some(run) = &mut block.run {
                change(run);
            }
        })
    }

    /// The session a new block goes to: its parent's, the one it asked for,
    /// or the host's own.
    fn session_for(&self, new: &NewRow) -> SessionKey {
        let parent = new.bound_to.and_then(|key| self.model.block(key));
        let mut sessions = self.model.sessions();
        let named = sessions.find(|session| Some(&session.name) == new.session.as_ref());
        parent
            .map(|parent| parent.session)
            .or_else(|| named.map(|session| session.key))
            .unwrap_or_else(|| self.model.intake())
    }

    pub(super) fn add(&mut self, new: NewRow) -> Result<(BlockKey, RunId), Refused> {
        let now = self.now();
        let session = self.session_for(&new);
        let key = new
            .key
            .unwrap_or_else(|| BlockKey::from_bytes(self.fresh()));
        let why = if new.facts.placeable {
            Why::NotPlaced
        } else {
            Why::NoView
        };
        let earlier = new.external.as_ref().and_then(|id| {
            let row = self.model.external(&new.creator, id)?;
            row.last_run
        });
        let run = earlier.unwrap_or_default().next();
        let revision = new.external.as_ref().and_then(|id| {
            let row = self.model.external(&new.creator, id)?;
            row.last_revision
        });
        let revision = revision.map_or(Revision::FIRST, Revision::next);
        let started = Run {
            id: run,
            server: self.server,
            generation: new.generation,
            state: new.state,
            started: now,
            ended: None,
            outcome: None,
            proc: None,
            stop: None,
            why: None,
        };
        let block = Block {
            key,
            alias: self.model.next_alias(),
            session,
            home: Home::Here,
            borrowed: false,
            facts: new.facts.into(),
            made_by: match &new.contributed {
                Some(added) => FlavorRef {
                    creator: new.creator.clone(),
                    flavor: added.flavor.clone(),
                    from: Some(added.from.clone()),
                    base: Some(new.base.clone()),
                },
                None => FlavorRef {
                    creator: new.creator.clone(),
                    flavor: new.base.clone(),
                    from: None,
                    base: None,
                },
            }
            .into(),
            name: new.name,
            tags: BTreeSet::new(),
            detached: Some(
                Detached {
                    why: why.into(),
                    since: now,
                }
                .into(),
            ),
            bound_to: new.bound_to,
            runs_in: new.runs_in,
            started_by: new.started_by.into(),
            acts_for: new.acts_for.into(),
            reach: new.reach,
            created: now,
            on_end: OnEnd::Remove,
            run: Some(started.into()),
            external: new.external.clone(),
            needs: BTreeSet::new(),
            revision,
            chosen: Chosen::default().into(),
            extra: Extra::new(),
        };
        self.edit(|rows| {
            rows.next_alias.0 += 1;
            rows.blocks.push(block);
            let Some(id) = new.external else { return };
            let known = |row: &External| (&row.creator, &row.id) == (&new.creator, &id);
            if !rows.externals.iter().any(known) {
                rows.externals.push(External {
                    creator: new.creator,
                    id,
                    block: key,
                    closed: None,
                    last_run: None,
                    last_revision: None,
                    left: None,
                    unshared: false,
                    given: false,
                    reach: None,
                    extra: Extra::new(),
                });
            }
        })?;
        Ok((key, run))
    }

    /// Take a block and what is bound to it out, and say which went. Only
    /// the one a person named stays closed.
    pub(super) fn remove(
        &mut self,
        key: BlockKey,
        closed_by_a_person: bool,
    ) -> Result<Vec<BlockKey>, Refused> {
        let now = self.now();
        let gone = self.model.with_bound(key);
        self.edit(|rows| {
            for row in &mut rows.externals {
                let mut blocks = rows.blocks.iter().filter(|block| gone.contains(&block.key));
                let run = blocks.find(|block| block.key == row.block);
                let run = run.and_then(|block| block.run.as_ref()).map(|run| run.id);
                row.last_run = run.or(row.last_run);
                let mut blocks = rows.blocks.iter();
                let block = blocks.find(|block| block.key == row.block);
                let revision = block.map(|block| block.revision);
                row.last_revision = revision.or(row.last_revision);
            }
            rows.blocks.retain(|block| !gone.contains(&block.key));
            for tab in &mut rows.tabs {
                if let Some(rest) = tab.layout.retain(|block| !gone.contains(&block)) {
                    tab.layout = rest;
                }
            }
            let emptied: Vec<_> = rows
                .tabs
                .iter()
                .filter(|tab| tab.blocks().all(|block| gone.contains(&block)))
                .map(|tab| tab.key)
                .collect();
            rows.tabs.retain(|tab| !emptied.contains(&tab.key));
            for session in &mut rows.sessions {
                session.tabs.retain(|tab| !emptied.contains(tab));
            }
            let mut named = rows.externals.iter_mut();
            if let Some(external) = named.find(|row| row.block == key && closed_by_a_person) {
                external.closed = Some(now);
            }
        })?;
        Ok(gone)
    }

    pub(super) fn reopen(&mut self, creator: &CreatorName, id: &ExternalId) -> Result<(), Refused> {
        self.edit(|rows| {
            let mut rows = rows.externals.iter_mut();
            if let Some(row) = rows.find(|row| (&row.creator, &row.id) == (creator, id)) {
                row.closed = None;
            }
        })
    }

    /// Give a block a tab of its own.
    pub(super) fn place(&mut self, key: BlockKey) -> Result<(), Refused> {
        let tab = TabKey::from_bytes(self.fresh());
        let session = self.model.block(key).map(|block| block.session);
        let session = session.ok_or_else(|| Refused::new("no such block"))?;
        self.edit(|rows| {
            for block in rows.blocks.iter_mut().filter(|block| block.key == key) {
                block.detached = None;
                block.revision = block.revision.next();
            }
            for row in rows.sessions.iter_mut().filter(|row| row.key == session) {
                row.tabs.push(tab);
            }
            rows.tabs.push(Tab {
                key: tab,
                session,
                name: None,
                locked: false,
                layout: LayoutNode::Leaf(key.into()),
                needs: BTreeSet::new(),
                revision: Revision::FIRST,
                extra: Extra::new(),
            });
        })
    }

    pub(super) fn end(&mut self, key: BlockKey, outcome: Outcome) -> Result<(), Refused> {
        let now = self.now();
        self.set_run(key, |run| {
            run.state = outcome.ends_in();
            run.ended = Some(now);
            run.outcome = Some(outcome.into());
        })
    }

    /// Everything stored, as text.
    pub(super) fn store(&self) -> Result<Stored, Refused> {
        let rows = self.model.clone().into_rows();
        Ok(Stored {
            sessions: write_all(&rows.sessions)?,
            tabs: write_all(&rows.tabs)?,
            blocks: write_all(&rows.blocks)?,
            externals: write_all(&rows.externals)?,
            stops: write_all(&rows.stops)?,
        })
    }

    /// Become what `stored` says, in a new process.
    pub(super) fn load(&mut self, stored: &Stored) -> Result<(), Refused> {
        let sessions = read_all(&stored.sessions)?;
        let tabs = read_all(&stored.tabs)?;
        let blocks = read_all(&stored.blocks)?;
        let externals = read_all(&stored.externals)?;
        let stops = read_all(&stored.stops)?;
        self.server = InstanceId::from_bytes(self.fresh());
        self.edit(|rows| {
            rows.sessions = sessions;
            rows.tabs = tabs;
            rows.blocks = blocks;
            rows.externals = externals;
            rows.stops = stops;
        })
    }
}

fn write_all<T: serde::Serialize>(rows: &[T]) -> Result<Vec<String>, Refused> {
    let rows = rows.iter().map(write_row).collect::<Result<_, _>>();
    rows.map_err(|error| Refused::new(error.to_string()))
}

fn read_all<T: serde::de::DeserializeOwned>(rows: &[String]) -> Result<Vec<T>, Refused> {
    let rows = rows
        .iter()
        .map(|row| read_row(row))
        .collect::<Result<_, _>>();
    rows.map_err(|error| Refused::new(error.to_string()))
}

/// The declared flavor a block stands on, and the plugin's flavor it was
/// opened by.
pub(super) fn base_of(block: &Block) -> (FlavorName, Option<Contributed>) {
    let made_by = &block.made_by;
    let contributed = made_by.from.clone().map(|from| Contributed {
        flavor: made_by.flavor.clone(),
        from,
    });
    let base = made_by.base.as_ref().unwrap_or(&made_by.flavor);
    (base.clone(), contributed)
}
