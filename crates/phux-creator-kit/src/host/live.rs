//! What the host knows about running blocks and does not store.

use std::collections::BTreeMap;

use phux_core::block::{Attribution, CreatorName, OutsideKind, Party};
use phux_core::{OperationId, PrincipalId, Stamp};
use phux_resource::creator::{
    Ask, AskId, Cut, Delivery, Flavor, InputVerdict, Item, LogRecord, MAX_OPEN_ASKS,
    MAX_OPEN_ASKS_BYTES, MAX_RECORD_BYTES, MAX_RECORD_GAP, MAX_SNAPSHOT_BYTES, NewSnapshot,
    SnapshotValue, Status, Tag, vouched,
};

/// One running block's outputs, state and open questions.
#[derive(Debug, Default)]
pub(super) struct Live {
    pub(super) status: Status,
    pub(super) asks: BTreeMap<AskId, Ask>,
    /// Questions that were answered or withdrawn.
    pub(super) asked: BTreeMap<AskId, u64>,
    pub(super) logs: BTreeMap<Tag, Log>,
    pub(super) snapshots: BTreeMap<Tag, SnapshotValue>,
    pub(super) streams: BTreeMap<Tag, Stream>,
    /// Each event and the size of its body: events are passed on, not kept.
    pub(super) events: Vec<(Tag, usize)>,
    pub(super) inputs: BTreeMap<OperationId, InputVerdict>,
}

#[derive(Debug, Default)]
pub(super) struct Log {
    /// The newest records, at most [`MAX_LOG_BYTES`] of them.
    pub(super) records: Vec<LogRecord>,
    /// How many there ever were, those that are missing included.
    count: u64,
    pub(super) gaps: Vec<(u64, u64)>,
    /// The highest number the creator gave one.
    pub(super) source: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Stream {
    pub(super) seq: u64,
    pub(super) bytes: Vec<u8>,
    pub(super) cuts: Vec<Cut>,
}

/// Most bytes of records one log keeps. The oldest go first.
const MAX_LOG_BYTES: usize = 4 * 1024 * 1024;

impl Log {
    fn trim(&mut self) {
        let sizes = self
            .records
            .iter()
            .rev()
            .map(|record| record.body.len() + 64);
        let mut total = 0;
        let fits = sizes.take_while(|size| {
            total += size;
            total <= MAX_LOG_BYTES
        });
        let drop = self.records.len() - fits.count();
        self.records.drain(..drop);
    }
}

impl Live {
    /// Add `item`, or say what is wrong with it.
    pub(super) fn add(
        &mut self,
        flavor: &Flavor,
        output: &Tag,
        item: Item,
        creator: &CreatorName,
        now: Stamp,
    ) -> Result<(), String> {
        let spec = flavor.output(output.as_str());
        let spec = spec.ok_or_else(|| format!("output {output} is not declared"))?;
        let offers = |format: &Tag| {
            let known = spec.formats.contains(format);
            known
                .then_some(())
                .ok_or_else(|| format!("{output} is never in {format}"))
        };
        match (spec.delivery, item) {
            (Delivery::Stream, Item::Chunk { seq, body }) => {
                let stream = self.streams.entry(output.clone()).or_default();
                if seq != stream.seq + 1 {
                    return Err(format!("{output} went from {} to {seq}", stream.seq));
                }
                stream.seq = seq;
                stream.bytes.extend_from_slice(&body);
                Ok(())
            }
            (Delivery::Stream, Item::Cut { cut, .. }) => {
                offers(&cut.format)?;
                let stream = self.streams.entry(output.clone()).or_default();
                if cut.after < stream.seq {
                    return Err(format!("{output} was cut before {}", stream.seq));
                }
                stream.seq = cut.after;
                stream.cuts.push(cut);
                Ok(())
            }
            (Delivery::Log, Item::Record(record)) => {
                if record.body.len() > MAX_RECORD_BYTES {
                    return Err(format!("a record of {output} is too large"));
                }
                let by = record.by.map(|by| vouched(by, creator)).transpose();
                let by = by.map_err(|refused| refused.why)?;
                let log = self.logs.entry(output.clone()).or_default();
                if record.source_seq == Some(0) {
                    return Err("the first record is number 1, not 0".to_owned());
                }
                if record.source_seq.is_some() && record.source_seq <= log.source {
                    return Ok(());
                }
                if let Some(seq) = record.source_seq {
                    let missed = seq - log.source.unwrap_or_default() - 1;
                    let count = log.count.checked_add(missed);
                    let count = count.filter(|_| missed <= MAX_RECORD_GAP);
                    let count =
                        count.ok_or_else(|| format!("number {seq} is far past the last"))?;
                    if missed > 0 {
                        log.gaps.push((log.count + 1, count));
                        log.count = count;
                    }
                }
                log.source = record.source_seq.or(log.source);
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
                log.trim();
                Ok(())
            }
            (Delivery::Snapshot, Item::Snapshot(value)) => {
                offers(&value.format)?;
                self.set(output, value)
            }
            (delivery, _) => Err(format!("{output} is a {delivery:?}, and got another item")),
        }
    }

    fn set(&mut self, output: &Tag, value: NewSnapshot) -> Result<(), String> {
        if value.body.len() > MAX_SNAPSHOT_BYTES {
            return Err(format!("a value of {output} is too large"));
        }
        let version = self.snapshots.get(output).map_or(0, |old| old.version) + 1;
        let value = SnapshotValue { version, value };
        self.snapshots.insert(output.clone(), value);
        Ok(())
    }

    /// Ask, or say why not. Asking the same again is what a creator does
    /// after it comes back.
    pub(super) fn ask(&mut self, ask: Ask) -> Result<(), String> {
        ask.check().map_err(|refused| refused.why)?;
        let settled = self.asked.get(&ask.id);
        if settled.is_some_and(|revision| ask.revision <= *revision) {
            return Err(format!("asks {} again after it was settled", ask.id));
        }
        if let Some(old) = self.asks.get(&ask.id) {
            let changed = *old != ask;
            if ask.revision < old.revision || (changed && ask.revision == old.revision) {
                return Err(format!("changed {} without raising its revision", ask.id));
            }
        }
        if self.asks.len() >= MAX_OPEN_ASKS && !self.asks.contains_key(&ask.id) {
            return Err(format!("asks more than {MAX_OPEN_ASKS} things at once"));
        }
        let size = |ask: &Ask| serde_json::to_vec(ask).map_or(usize::MAX, |json| json.len());
        let others = self.asks.values().filter(|open| open.id != ask.id);
        let total = others.map(size).fold(size(&ask), usize::saturating_add);
        if total > MAX_OPEN_ASKS_BYTES {
            return Err(format!(
                "its open questions are over {MAX_OPEN_ASKS_BYTES} bytes together"
            ));
        }
        self.asks.insert(ask.id.clone(), ask);
        Ok(())
    }

    pub(super) fn settle(&mut self, ask: &AskId) {
        if let Some(over) = self.asks.remove(ask) {
            self.asked.insert(over.id, over.revision);
        }
    }
}

/// Whether core has evidence that `who` is a person. An outside creator's
/// word for it is not evidence.
pub(super) fn is_a_person(who: &Attribution) -> bool {
    let owner = Party::Principal(PrincipalId::Owner.into());
    let issued = phux_core::block::Evidence::Issued;
    who.party.known() == Some(&owner) && who.evidence.known() == Some(&issued)
}

/// Whether `who` is a person in the words of the creator that names them.
pub(super) fn is_said_to_be_a_person(who: &Attribution) -> bool {
    match who.party.known() {
        Some(Party::Outside { kind, .. }) => kind.known() == Some(&OutsideKind::Person),
        _ => is_a_person(who),
    }
}
