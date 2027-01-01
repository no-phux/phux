//! The rest of the server as the registry sees it: a queue of what happened.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use phux_core::block::{BlockKey, CreatorName, Payload, RunId};
use phux_core::{InstanceId, ProcIdentity, Stamp};
use phux_resource::creator::{
    Access, Delivery, Flavor, Item, OutputSpec, Refused, RunAt, SnapshotValue, Tag,
};

use super::starters::Starter;
use super::terminal;
use crate::creators::{Around, News, Snapshot};
use crate::workload::ReloadingWorkloadRegistry;

/// Something that happened, for [`super::host::Server::tell`].
#[derive(Debug)]
pub(super) enum Heard {
    /// Records or live state changed.
    News(News),
    /// A run put something out.
    Output { at: RunAt, output: Tag, item: Item },
    /// An output that shows only its newest has a new one ([`Rest::newest`]).
    Newest { at: RunAt, output: Tag },
}

/// What happened and was not told yet, in order.
#[derive(Debug)]
pub(super) struct Rest {
    server: InstanceId,
    heard: VecDeque<Heard>,
    /// The last chunk of each stream.
    streams: BTreeMap<(BlockKey, RunId, Tag), u64>,
    /// The newest of each output that shows only that. It outlives its run,
    /// until the next one shows something, so that the last picture of what
    /// has ended can still be looked at.
    newest: BTreeMap<(BlockKey, Tag), (RunId, Snapshot)>,
    /// Who is paired, when anybody can be.
    pub(super) records: Option<Arc<ReloadingWorkloadRegistry>>,
    /// The pairing store, which has what a guest's browser comes with.
    pub(super) tokens: PathBuf,
}

impl Rest {
    pub(super) const fn new(server: InstanceId) -> Self {
        Self {
            server,
            heard: VecDeque::new(),
            streams: BTreeMap::new(),
            newest: BTreeMap::new(),
            records: None,
            tokens: PathBuf::new(),
        }
    }

    /// The key that starts this block, if somebody has one.
    pub(super) fn starter_of(&self, block: BlockKey) -> Option<Starter> {
        Starter::of(self.records.as_deref()?, block)
    }

    /// What an output shows now.
    pub(super) fn newest(
        &self,
        block: BlockKey,
        run: RunId,
        output: &Tag,
    ) -> Option<&SnapshotValue> {
        let (of, newest) = self.newest.get(&(block, output.clone()))?;
        newest.value().filter(|_| *of == run)
    }

    pub(super) fn next(&mut self) -> Option<Heard> {
        self.heard.pop_front()
    }

    /// A run is over, or its block is gone.
    pub(super) fn forget(&mut self, block: BlockKey, run: Option<RunId>) {
        let over = |of: RunId| run.is_none_or(|run| run == of);
        self.streams
            .retain(|(key, of, _), _| *key != block || !over(*of));
        if run.is_none() {
            self.newest.retain(|(key, _), _| *key != block);
        }
    }

    fn follow(&mut self, at: RunAt, spec: &OutputSpec, item: Item) -> Result<Heard, Refused> {
        let output = spec.name.clone();
        let last = self.streams.entry((at.block, at.run, output.clone()));
        let last = last.or_default();
        match &item {
            Item::Chunk { seq, .. } if *seq == *last + 1 => *last = *seq,
            Item::Chunk { seq, .. } => {
                return Err(Refused::new(format!("{output}: {seq} after {last}")));
            }
            Item::Cut { cut, .. } if spec.formats.contains(&cut.format) => *last = cut.after,
            Item::Cut { cut, .. } => {
                return Err(Refused::new(format!("{output} is never in {}", cut.format)));
            }
            _ => return Err(Refused::new(format!("{output} is a stream"))),
        }
        Ok(Heard::Output { at, output, item })
    }

    pub(super) fn replace(
        &mut self,
        at: RunAt,
        spec: &OutputSpec,
        item: Item,
    ) -> Result<Heard, Refused> {
        let output = spec.name.clone();
        let Item::Snapshot(value) = item else {
            return Err(Refused::new(format!("{output} shows only its newest")));
        };
        let new = || (at.run, Snapshot::new(at.run, self.server));
        let kept = self.newest.entry((at.block, output.clone()));
        let kept = kept.or_insert_with(new);
        if kept.0 != at.run {
            *kept = new();
        }
        kept.1.set(value, &spec.formats)?;
        Ok(Heard::Newest { at, output })
    }
}

impl Around for Rest {
    fn output(
        &mut self,
        at: RunAt,
        flavor: &Flavor,
        output: &Tag,
        item: Item,
        _: &CreatorName,
        _: Stamp,
    ) -> Result<(), Refused> {
        let spec = flavor.output(output.as_str());
        let spec = spec.ok_or_else(|| Refused::new(format!("output {output} is not declared")))?;
        let heard = match spec.delivery {
            Delivery::Stream => self.follow(at, spec, item)?,
            Delivery::Snapshot => self.replace(at, spec, item)?,
            // Taken and let go: nobody can open a log yet, and a creator that
            // writes one is not at fault.
            Delivery::Log => return Ok(()),
        };
        self.heard.push_back(heard);
        Ok(())
    }

    fn logs(&self, _: BlockKey, _: RunId) -> BTreeMap<Tag, u64> {
        BTreeMap::new()
    }

    fn access(&mut self, _: BlockKey, _: RunId) -> Option<Access> {
        None
    }

    fn starts_with(&self, block: BlockKey, has_run: bool, stored: Payload) -> Payload {
        if self.begins_as_made(block) {
            return Payload {
                options: terminal::as_made(stored.options),
                saved: None,
            };
        }
        if !has_run {
            return stored;
        }
        Payload {
            options: terminal::has_run(stored.options),
            ..stored
        }
    }

    fn begins_as_made(&self, block: BlockKey) -> bool {
        self.starter_of(block).is_some()
    }

    /// Never: this server has seen no process that a program of its own names.
    fn has_seen(&self, _: &ProcIdentity) -> bool {
        false
    }

    fn news(&mut self, news: News) {
        self.heard.push_back(Heard::News(news));
    }
}
