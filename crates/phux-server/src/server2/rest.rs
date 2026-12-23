//! The rest of the server as the registry sees it: a queue of what happened.

use std::collections::{BTreeMap, VecDeque};

use phux_core::block::{BlockKey, CreatorName, RunId};
use phux_core::{ProcIdentity, Stamp};
use phux_resource::creator::{Access, Delivery, Flavor, Item, Refused, RunAt, Tag};

use crate::creators::{Around, News};

/// Something that happened, for [`super::host::Server::tell`].
#[derive(Debug)]
pub(super) enum Heard {
    /// Records or live state changed.
    News(News),
    /// A run put something out.
    Output { at: RunAt, output: Tag, item: Item },
}

/// What happened and was not told yet, in order.
#[derive(Debug, Default)]
pub(super) struct Rest {
    heard: VecDeque<Heard>,
    /// The last chunk of each stream.
    streams: BTreeMap<(BlockKey, RunId, Tag), u64>,
}

impl Rest {
    pub(super) fn next(&mut self) -> Option<Heard> {
        self.heard.pop_front()
    }

    /// A run is over, or its block is gone.
    pub(super) fn forget(&mut self, block: BlockKey, run: Option<RunId>) {
        let over = |of: RunId| run.is_none_or(|run| run == of);
        self.streams
            .retain(|(key, of, _), _| *key != block || !over(*of));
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
        if spec.delivery != Delivery::Stream {
            return Err(Refused::new("this server only takes streams yet"));
        }
        let last = self
            .streams
            .entry((at.block, at.run, output.clone()))
            .or_default();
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
        self.heard.push_back(Heard::Output {
            at,
            output: output.clone(),
            item,
        });
        Ok(())
    }

    fn logs(&self, _: BlockKey, _: RunId) -> BTreeMap<Tag, u64> {
        BTreeMap::new()
    }

    fn access(&mut self, _: BlockKey, _: RunId) -> Option<Access> {
        None
    }

    /// Only a program of its own names a process someone has to have seen,
    /// and none connects here yet.
    fn has_seen(&self, _: &ProcIdentity) -> bool {
        false
    }

    fn news(&mut self, news: News) {
        self.heard.push_back(Heard::News(news));
    }
}
