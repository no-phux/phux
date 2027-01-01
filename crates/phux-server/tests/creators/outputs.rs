//! The rest of the server: outputs in memory, a journal, and what was said.

use std::collections::BTreeMap;

use phux_core::block::{
    BlockKey, CreatorName, Delta, Event, Op, Outcome, Payload, RunId, Transition,
};
use phux_core::{OperationId, ProcIdentity, Stamp};
use phux_resource::creator::{
    Access, Delivery, Flavor, Item, LogRecord, MAX_RECORD_BYTES, MAX_RECORD_GAP,
    MAX_SNAPSHOT_BYTES, Refused, RunAt, Secret, SnapshotValue, Tag, vouched,
};
use phux_server::creators::{Around, News};

#[derive(Debug, Default)]
pub struct Log {
    pub records: Vec<LogRecord>,
    count: u64,
    source: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Rest {
    pub logs: BTreeMap<(BlockKey, RunId, Tag), Log>,
    pub snapshots: BTreeMap<(BlockKey, Tag), SnapshotValue>,
    pub streams: BTreeMap<(BlockKey, Tag), (u64, Vec<u8>)>,
    /// Every transition, as a journal would keep it.
    pub journal: Vec<Transition>,
    /// What was asked by name. A report may have a name that is taken back.
    pub asked: Vec<(OperationId, Op)>,
    /// Everything else that was said, in words.
    pub news: Vec<String>,
    pub seen: Vec<ProcIdentity>,
    pub ended: BTreeMap<(BlockKey, RunId), Outcome>,
    pub access: BTreeMap<(BlockKey, RunId), Vec<Access>>,
    pub given: u32,
}

impl Rest {
    fn forget(&mut self, block: BlockKey) {
        self.logs.retain(|(key, ..), _| *key != block);
        self.snapshots.retain(|(key, _), _| *key != block);
        self.streams.retain(|(key, _), _| *key != block);
        // What a journal says of a block names it by its key.
        let key = block.to_string();
        self.asked
            .retain(|(_, op)| !serde_json::to_string(op).unwrap().contains(&key));
        for entry in &mut self.journal {
            entry.deltas.retain(|delta| {
                let text = match delta {
                    Delta::PutBlock(row) => serde_json::to_string(&**row).unwrap(),
                    Delta::PutReceipt(row) => serde_json::to_string(&**row).unwrap(),
                    _ => String::new(),
                };
                !text.contains(&key)
            });
            let receipt = entry.receipt.as_ref();
            let text = receipt.map(|receipt| serde_json::to_string(receipt).unwrap());
            if text.is_some_and(|text| text.contains(&key)) {
                entry.receipt = None;
            }
        }
    }

    fn log(&mut self, at: RunAt, output: &Tag) -> &mut Log {
        let key = (at.block, at.run, output.clone());
        self.logs.entry(key).or_default()
    }
}

impl Around for Rest {
    fn output(
        &mut self,
        at: RunAt,
        flavor: &Flavor,
        output: &Tag,
        item: Item,
        by: &CreatorName,
        now: Stamp,
    ) -> Result<(), Refused> {
        let spec = flavor.output(output.as_str());
        let spec = spec.ok_or_else(|| Refused::new(format!("output {output} is not declared")))?;
        let offers = |format: &Tag| {
            let known = spec.formats.contains(format);
            let why = || Refused::new(format!("{output} is never in {format}"));
            known.then_some(()).ok_or_else(why)
        };
        match (spec.delivery, item) {
            (Delivery::Stream, Item::Chunk { seq, body }) => {
                let stream = self.streams.entry((at.block, output.clone())).or_default();
                if seq != stream.0 + 1 {
                    return Err(Refused::new(format!("{output}: {} to {seq}", stream.0)));
                }
                stream.0 = seq;
                stream.1.extend_from_slice(&body);
            }
            (Delivery::Stream, Item::Cut { cut, .. }) => {
                offers(&cut.format)?;
                let stream = self.streams.entry((at.block, output.clone())).or_default();
                *stream = (cut.after, cut.body.to_vec());
            }
            (Delivery::Log, Item::Record(record)) => {
                if record.body.len() > MAX_RECORD_BYTES {
                    return Err(Refused::new("too large"));
                }
                let by = record.by.map(|who| vouched(who, by)).transpose()?;
                let log = self.log(at, output);
                match record.source_seq {
                    Some(0) => return Err(Refused::new("the first record is number 1")),
                    Some(seq) if Some(seq) <= log.source => return Ok(()),
                    Some(seq) => {
                        let missed = seq - log.source.unwrap_or(0) - 1;
                        if missed > MAX_RECORD_GAP {
                            return Err(Refused::new("far past the last"));
                        }
                        log.count += missed;
                        log.source = Some(seq);
                    }
                    None => {}
                }
                log.count += 1;
                log.records.push(LogRecord {
                    seq: log.count,
                    at: record.at.map_or(now, |at| at.min(now)),
                    kind: record.kind,
                    by,
                    withheld: record.withheld,
                    body: record.body,
                    source_seq: record.source_seq,
                });
            }
            (Delivery::Snapshot, Item::Snapshot(value)) => {
                offers(&value.format)?;
                if value.body.len() > MAX_SNAPSHOT_BYTES {
                    return Err(Refused::new("too large"));
                }
                let key = (at.block, output.clone());
                let version = self.snapshots.get(&key).map_or(0, |old| old.version) + 1;
                let value = SnapshotValue { version, value };
                self.snapshots.insert(key, value);
            }
            _ => return Err(Refused::new(format!("{output} takes another item"))),
        }
        Ok(())
    }

    fn logs(&self, block: BlockKey, run: RunId) -> BTreeMap<Tag, u64> {
        let logs = self.logs.iter();
        let own = logs.filter(|((key, of, _), _)| (*key, *of) == (block, run));
        own.filter_map(|((_, _, name), log)| Some((name.clone(), log.source?)))
            .collect()
    }

    fn access(&mut self, block: BlockKey, run: RunId) -> Option<Access> {
        self.given += 1;
        let mut token = [7; 32];
        token[..4].copy_from_slice(&self.given.to_be_bytes());
        let access = Access {
            socket: format!("/run/phux/{block}.{}.sock", self.given).into(),
            token: Some(Secret::from_bytes(token)),
        };
        let all = self.access.entry((block, run)).or_default();
        all.push(access.clone());
        Some(access)
    }

    fn begins_as_made(&self, _: BlockKey) -> bool {
        false
    }

    fn starts_with(&self, _: BlockKey, _: bool, stored: Payload) -> Payload {
        stored
    }

    fn has_seen(&self, proc: &ProcIdentity) -> bool {
        self.seen.contains(proc)
    }

    fn news(&mut self, news: News) {
        match news {
            News::Committed(commit) => {
                let commit = *commit;
                let asked = commit.operation.map(|operation| (operation, commit.op));
                self.asked.extend(asked);
                let transition = commit.transition;
                for event in &transition.events {
                    if let Event::RunChanged {
                        block,
                        run,
                        outcome: Some(outcome),
                        ..
                    } = event
                        && let Some(outcome) = outcome.known()
                    {
                        self.ended.insert((*block, *run), outcome.clone());
                    }
                }
                self.journal.push(transition);
            }
            News::Forget(block) => {
                self.forget(block);
                self.news.push(format!("forget {block}"));
            }
            other => self.news.push(format!("{other:?}")),
        }
    }
}
