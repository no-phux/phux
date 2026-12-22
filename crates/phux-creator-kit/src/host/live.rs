//! What the host knows about running blocks and does not store.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{Attribution, CreatorName, Opaque, OutsideKind, Party};
use phux_core::{OperationId, PrincipalId, Stamp};
use phux_resource::creator::{
    Ask, AskId, Cut, Delivery, Flavor, InputVerdict, Item, LogRecord, MAX_RECORD_BYTES,
    MAX_SNAPSHOT_BYTES, NewSnapshot, SnapshotValue, Status, Tag,
};

/// One running block's outputs, state and open questions.
#[derive(Debug, Default)]
pub(super) struct Live {
    pub(super) status: Status,
    pub(super) asks: BTreeMap<AskId, Ask>,
    /// Questions that were answered or withdrawn.
    pub(super) asked: BTreeSet<AskId>,
    pub(super) logs: BTreeMap<Tag, Log>,
    pub(super) snapshots: BTreeMap<Tag, SnapshotValue>,
    pub(super) streams: BTreeMap<Tag, Stream>,
    pub(super) events: Vec<(Tag, Opaque)>,
    pub(super) inputs: BTreeMap<OperationId, InputVerdict>,
}

#[derive(Debug, Default)]
pub(super) struct Log {
    pub(super) records: Vec<LogRecord>,
    /// The highest number the creator gave one.
    source: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Stream {
    pub(super) seq: u64,
    pub(super) bytes: Vec<u8>,
    pub(super) cuts: Vec<Cut>,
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
                let by = record.by.map(|by| by.vouched(creator)).transpose();
                let by = by.map_err(|refused| refused.why)?;
                let log = self.logs.entry(output.clone()).or_default();
                if record.source_seq.is_some() && record.source_seq <= log.source {
                    return Ok(());
                }
                log.source = record.source_seq.or(log.source);
                log.records.push(LogRecord {
                    seq: log.records.len() as u64 + 1,
                    at: record.at.map_or(now, |at| at.min(now)),
                    kind: record.kind,
                    by,
                    withheld: record.withheld,
                    body: record.body,
                    source_seq: record.source_seq,
                });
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
        if self.asked.contains(&ask.id) {
            return Err(format!("asks {} again after it was settled", ask.id));
        }
        if let Some(old) = self.asks.get(&ask.id) {
            let changed = *old != ask;
            if ask.revision < old.revision || (changed && ask.revision == old.revision) {
                return Err(format!("changed {} without raising its revision", ask.id));
            }
        }
        self.asks.insert(ask.id.clone(), ask);
        Ok(())
    }

    pub(super) fn settle(&mut self, ask: &AskId) {
        if self.asks.remove(ask).is_some() {
            self.asked.insert(ask.clone());
        }
    }
}

/// Bytes an item counts against its creator's credit.
pub(super) fn cost(item: &Item) -> u64 {
    let body = match item {
        Item::Chunk { body, .. } => body,
        Item::Cut { cut, .. } => &cut.body,
        Item::Record(record) => &record.body,
        Item::Snapshot(value) => &value.body,
    };
    body.len() as u64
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
