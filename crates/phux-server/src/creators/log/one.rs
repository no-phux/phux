//! One log: one output of one run.

use std::collections::VecDeque;

use phux_core::Stamp;
use phux_core::block::CreatorName;
use phux_resource::creator::{
    Body, LogRecord, MAX_RECORD_BYTES, MAX_RECORD_GAP, NewRecord, Refused, vouched,
};

use super::Added;

/// What a record takes besides its body and its texts.
pub(super) const RECORD_COST: usize = 512;

#[derive(Debug, Default)]
pub(super) struct Log {
    /// The newest records. Their numbers rise.
    records: VecDeque<LogRecord>,
    /// What they take together.
    bytes: usize,
    /// The number of the newest there ever was, lost and dropped ones
    /// included.
    last: u64,
    /// The highest number the creator gave one.
    source: Option<u64>,
}

/// Everything about a log that goes on in another server process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogKept {
    /// The records, the oldest first.
    pub records: Vec<LogRecord>,
    /// The number of the newest there ever was.
    pub last: u64,
    /// The highest number the creator gave one.
    pub source: Option<u64>,
}

/// What comes after a number.
#[derive(Debug)]
pub(super) enum After<'a> {
    Record(&'a LogRecord),
    /// Everything up to this one is missing.
    Missing(u64),
    Nothing,
    /// There never was such a number.
    Beyond,
}

impl Log {
    pub(super) const fn bytes(&self) -> usize {
        self.bytes
    }

    pub(super) const fn source(&self) -> Option<u64> {
        self.source
    }

    /// Add what the creator `by` says, unless it said it before. A refusal
    /// leaves the log as it was.
    pub(super) fn add(
        &mut self,
        record: NewRecord,
        by: &CreatorName,
        now: Stamp,
    ) -> Result<Added, Refused> {
        if record.body.len() > MAX_RECORD_BYTES {
            return Err(Refused::new(format!(
                "a record may have {MAX_RECORD_BYTES} bytes"
            )));
        }
        let Some(missed) = self.missed_before(record.source_seq)? else {
            return Ok(Added::Repeat);
        };
        let who = record.by.map(|who| vouched(who, by)).transpose()?;
        let seq = (self.last.checked_add(missed)).and_then(|last| last.checked_add(1));
        let seq = seq.ok_or_else(|| Refused::new("the log has no numbers left"))?;
        self.last = seq;
        self.source = record.source_seq.or(self.source);
        self.push(LogRecord {
            seq,
            at: record.at.map_or(now, |at| at.min(now)),
            kind: record.kind,
            by: who,
            withheld: record.withheld,
            // A part of something larger would keep all of that in memory.
            body: Body(bytes::Bytes::copy_from_slice(&record.body)),
            source_seq: record.source_seq,
        });
        Ok(Added::As(seq))
    }

    /// How many records were lost before the one the creator gives the number
    /// `source`. None when that one is here already.
    fn missed_before(&self, source: Option<u64>) -> Result<Option<u64>, Refused> {
        let Some(source) = source else {
            return Ok(Some(0));
        };
        if source == 0 {
            return Err(Refused::new("the first record is number 1, not 0"));
        }
        let newest = self.source.unwrap_or(0);
        if source <= newest {
            return Ok(None);
        }
        let missed = source - newest - 1;
        if missed > MAX_RECORD_GAP {
            let why = format!("number {source} is far past the last");
            return Err(Refused::new(why));
        }
        Ok(Some(missed))
    }

    fn push(&mut self, record: LogRecord) {
        self.bytes += cost(&record);
        self.records.push_back(record);
    }

    pub(super) fn drop_oldest(&mut self) {
        if let Some(oldest) = self.records.pop_front() {
            self.bytes -= cost(&oldest);
        }
    }

    pub(super) fn after(&self, after: u64) -> After<'_> {
        if after >= self.last {
            return if after == self.last {
                After::Nothing
            } else {
                After::Beyond
            };
        }
        let at = self.records.partition_point(|record| record.seq <= after);
        match self.records.get(at) {
            Some(record) if record.seq == after + 1 => After::Record(record),
            Some(record) => After::Missing(record.seq - 1),
            None => After::Missing(self.last),
        }
    }

    /// The number before the newest `count` records.
    pub(super) fn before_newest(&self, count: usize) -> u64 {
        let skipped = self.records.len().saturating_sub(count);
        let first = self.records.get(skipped);
        first.map_or(self.last, |first| first.seq - 1)
    }

    pub(super) fn keep(&self) -> LogKept {
        LogKept {
            records: self.records.iter().cloned().collect(),
            last: self.last,
            source: self.source,
        }
    }

    pub(super) fn from_kept(kept: LogKept) -> Result<Self, Refused> {
        let mut log = Self {
            source: kept.source,
            ..Self::default()
        };
        for record in kept.records {
            if record.seq <= log.last || record.seq > kept.last {
                return Err(Refused::new("the numbers of a kept log don't rise"));
            }
            if record.body.len() > MAX_RECORD_BYTES || record.source_seq > kept.source {
                return Err(Refused::new("a kept log has a record it can't have"));
            }
            log.last = record.seq;
            log.push(record);
        }
        log.last = kept.last;
        Ok(log)
    }
}

/// What a record takes in memory, about.
fn cost(record: &LogRecord) -> usize {
    let label = record.by.as_ref().and_then(|by| by.label.as_ref());
    RECORD_COST + record.body.len() + record.kind.as_str().len() + label.map_or(0, String::len)
}
