//! The log of one agent's session: its records, and what was said of each
//! addition. The records, their check and their form are those of 1.x.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use phux_agent_session::session::record::{MAX_RECORD_BYTES, RecordError, ValidRecord, validate};
use phux_agent_session::session::{RecordRing, StreamAsk, StreamEvidence};
use phux_core::OperationId;
use phux_core::block::Opaque;
use phux_protocol::v2::Activity;
use phux_protocol::v2::agent::{About, Added, Detail, Page, Read};
use phux_protocol::v2::talk::Offer;
use phux_protocol::v2::terminal::Asked;
use phux_resource::creator::{CallFailed, Refused, Status};
use serde::{Deserialize, Serialize};

use super::opaque;
use crate::state::now_stamp;

/// How a [`Log`] goes to the next server process: a line of JSON, and then the
/// records.
const FORMAT: &str = "agent.carried/1";

/// Most bytes added at once.
const MOST_ADDED: usize = 64 * 1024;

/// About how many bytes of records go into one [`Page`].
const PAGE_BYTES: usize = 256 * 1024;

/// Most additions of one session that are remembered, and most of its stops.
const REMEMBERED: usize = 256;

/// Most bytes of records in all sessions together. When it is reached, the
/// session that gets another one gives its oldest.
const MOST_KEPT: usize = 64 * 1024 * 1024;

/// How many bytes of records all sessions have.
pub(super) type Total = Arc<AtomicUsize>;

/// See the [module](self).
#[derive(Debug)]
pub(super) struct Log {
    head: Head,
    /// Whether it can be talked with, as far as that is known.
    talk: Option<Offer>,
    records: RecordRing,
    total: Total,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Head {
    says: Says,
    /// The number of the last record.
    seq: u64,
    /// When its agent said that it is over. Nothing is added any more then.
    #[serde(default)]
    ended: Option<u64>,
    /// What became of each addition, so that one that is sent again is not
    /// added twice.
    #[serde(default)]
    added: VecDeque<Addition>,
    /// What became of each request to stop the agent, for the same reason.
    #[serde(default)]
    stopped: VecDeque<(OperationId, Stopped)>,
}

/// Whether anything was stopped, or why nobody can say so.
type Stopped = Result<bool, CallFailed>;

/// What its records say. Whether it can be talked with is not in here: that is
/// found out in each server process anew.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Says {
    #[serde(flatten)]
    about: About,
    #[serde(default)]
    activity: Activity,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    over: bool,
}

/// One addition. The question that it asked is read from its record.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Addition {
    operation: OperationId,
    seq: u64,
    ts_ms: u64,
    /// The number of the record that asks a person.
    #[serde(default)]
    asks: Option<u64>,
}

impl Drop for Log {
    fn drop(&mut self) {
        self.total
            .fetch_sub(self.records.bytes(), Ordering::Relaxed);
    }
}

impl Log {
    /// An empty one. `records` says how much goes into it.
    pub(super) const fn new(about: About, records: RecordRing, total: Total) -> Self {
        let head = Head {
            says: Says {
                about,
                activity: Activity::Unknown,
                over: false,
            },
            seq: 0,
            ended: None,
            added: VecDeque::new(),
            stopped: VecDeque::new(),
        };
        Self {
            head,
            talk: None,
            records,
            total,
        }
    }

    pub(super) fn status(&self) -> Status {
        let Says {
            about,
            activity,
            over,
        } = self.head.says.clone();
        let detail = Detail {
            about,
            activity,
            over,
            talk: self.talk.clone().filter(|_| !over),
        };
        Status {
            detail: serde_json::to_value(detail).ok(),
            ..Status::default()
        }
    }

    /// What its records say.
    pub(super) const fn says(&self) -> &Says {
        &self.head.says
    }

    /// Whether its agent waits for a person.
    pub(super) fn is_asking(&self) -> bool {
        !self.head.says.over && self.head.says.activity == Activity::NeedsYou
    }

    pub(super) const fn is_over(&self) -> bool {
        self.head.says.over
    }

    /// Whose it is.
    pub(super) fn about(&self) -> About {
        self.head.says.about.clone()
    }

    /// Whether it can be talked with is this now. Says if that is news.
    pub(super) fn offers(&mut self, talk: Option<Offer>) -> bool {
        let is_new = self.talk != talk;
        self.talk = talk;
        is_new && !self.head.says.over
    }

    /// Whether it could be talked with when that was last looked for.
    pub(super) fn can_be_talked_with(&self) -> bool {
        let talk = self.talk.as_ref();
        !self.head.says.over && talk.is_some_and(|talk| talk.why.is_none())
    }

    /// What became of a request to stop the agent that was made before.
    pub(super) fn stopped(&self, operation: OperationId) -> Option<Stopped> {
        let mut stopped = self.head.stopped.iter();
        let had = stopped.find(|(had, _)| *had == operation)?;
        Some(had.1.clone())
    }

    /// Remember what became of one.
    pub(super) fn stops(&mut self, operation: OperationId, stopped: Stopped) {
        let all = &mut self.head.stopped;
        all.retain(|(had, _)| *had != operation);
        if all.len() == REMEMBERED {
            all.pop_front();
        }
        all.push_back((operation, stopped));
    }

    /// When its agent said that it is over.
    pub(super) const fn ended(&self) -> Option<u64> {
        self.head.ended
    }

    fn push(&mut self, record: Bytes) {
        let had = self.records.bytes();
        self.total.fetch_add(record.len(), Ordering::Relaxed);
        let had = had + record.len();
        self.records.push(record);
        self.total
            .fetch_sub(had - self.records.bytes(), Ordering::Relaxed);
        while self.total.load(Ordering::Relaxed) > MOST_KEPT {
            let Some(oldest) = self.records.evict() else {
                break;
            };
            self.total.fetch_sub(oldest.len(), Ordering::Relaxed);
        }
    }

    /// What became of an addition that was made before.
    pub(super) fn had(&self, operation: OperationId) -> Option<Added> {
        let mut added = self.head.added.iter();
        let had = added.find(|had| had.operation == operation)?;
        Some(self.told(*had))
    }

    fn told(&self, addition: Addition) -> Added {
        Added {
            seq: addition.seq,
            ts_ms: addition.ts_ms,
            asks: addition.asks.and_then(|seq| self.asked(seq)),
        }
    }

    /// What the record with this number asks, while it is kept.
    fn asked(&self, seq: u64) -> Option<Asked> {
        let after = usize::try_from(self.head.seq.checked_sub(seq)?).ok()?;
        let at = self.records.retained().checked_sub(after.checked_add(1)?)?;
        let line = self.records.records_from(at).next()?;
        let record = validate(line, false).ok()?.into_iter().next()?;
        let StreamAsk {
            id,
            question,
            suggestions,
        } = record.ask()?;
        Some(Asked {
            link: None,
            id: if id.is_empty() {
                format!("record-{seq}")
            } else {
                id
            },
            question,
            suggestions,
            many: false,
            for_program: true,
        })
    }

    /// Check, number and keep some records, all or none, and say how they are
    /// kept. What they are not taken for is said as `record_invalid: ` or
    /// `overflow: ` and why.
    pub(super) fn add(
        &mut self,
        operation: OperationId,
        bytes: &[u8],
    ) -> Result<(Added, Vec<Bytes>), Refused> {
        let invalid = |why: RecordError| Refused::new(format!("record_invalid: {why}"));
        let full = |why: &str| Refused::new(format!("overflow: {why}"));
        if bytes.len() > MOST_ADDED {
            return Err(full("at most 64 KiB are added at once"));
        }
        let records = validate(bytes, self.head.ended.is_some()).map_err(invalid)?;
        let ts_ms = now_stamp().as_millis();
        let mut seq = self.head.seq;
        let mut lines = Vec::with_capacity(records.len());
        let (mut says, mut asks) = (None, None);
        for record in &records {
            let next = seq.checked_add(1);
            seq = next.ok_or_else(|| full("the session is out of numbers"))?;
            let line = record.stamp(seq, ts_ms);
            if line.len() > MAX_RECORD_BYTES {
                return Err(invalid(RecordError::Oversized { len: line.len() }));
            }
            lines.push(line);
            says = record.evidence().map(activity).or(says);
            asks = record.ask().map(|_| seq).or(asks);
        }
        for line in &lines {
            self.push(line.clone());
        }
        self.head.seq = seq;
        if !records.is_empty() {
            // Before that there was nothing to record.
            self.head.says.about.begins();
        }
        if records.iter().any(ValidRecord::ends_session) {
            self.head.ended = Some(ts_ms);
            self.head.says.over = true;
        }
        if let Some(activity) = says {
            self.head.says.activity = activity;
        }
        let addition = Addition {
            operation,
            seq,
            ts_ms,
            // One that others came after is over.
            asks: asks.filter(|_| says == Some(Activity::NeedsYou)),
        };
        if self.head.added.len() == REMEMBERED {
            self.head.added.pop_front();
        }
        self.head.added.push_back(addition);
        Ok((self.told(addition), lines))
    }

    pub(super) fn page(&self, read: Read) -> Result<Page, serde_json::Error> {
        let kept = self.records.retained();
        let most = read.tail.map_or(kept, |tail| at_most(tail, kept));
        let new = read.after.map_or(kept, |after| {
            at_most(self.head.seq.saturating_sub(after), kept)
        });
        let count = most.min(new);
        let mut records = Vec::new();
        let mut bytes = 0;
        for line in self.records.records_from(kept - count) {
            bytes += line.len();
            // The first always fits.
            if bytes > PAGE_BYTES && !records.is_empty() {
                break;
            }
            records.push(serde_json::from_slice(line)?);
        }
        Ok(Page {
            about: self.head.says.about.clone(),
            before: self.head.seq - count as u64,
            more: records.len() < count,
            records,
        })
    }

    pub(super) fn write(&self) -> Result<Opaque, serde_json::Error> {
        let mut bytes = serde_json::to_vec(&self.head)?;
        bytes.push(b'\n');
        bytes.reserve_exact(self.records.bytes());
        for line in self.records.records() {
            bytes.extend_from_slice(line);
        }
        Ok(opaque(FORMAT, bytes))
    }

    /// Read what [`Self::write`] wrote, as far as it fits into `records`.
    pub(super) fn read(state: &Opaque, records: RecordRing, total: Total) -> Result<Self, String> {
        if *state.format != *FORMAT {
            return Err(format!("{} is not {FORMAT}", state.format));
        }
        let mut lines = state.bytes.split_inclusive(|byte| *byte == b'\n');
        let head = lines.next().unwrap_or_default();
        let mut log = Self {
            head: serde_json::from_slice(head).map_err(|why| why.to_string())?,
            talk: None,
            records,
            total,
        };
        for line in lines {
            // Not a slice of the whole, which would then stay as long as it.
            log.push(Bytes::copy_from_slice(line));
        }
        Ok(log)
    }
}

const fn activity(evidence: StreamEvidence) -> Activity {
    match evidence {
        StreamEvidence::Working => Activity::Working,
        StreamEvidence::Blocked => Activity::NeedsYou,
        StreamEvidence::Done => Activity::Done,
        StreamEvidence::Retract => Activity::Unknown,
    }
}

fn at_most(count: u64, most: usize) -> usize {
    usize::try_from(count).map_or(most, |count| count.min(most))
}

#[cfg(test)]
mod tests {
    use super::*;

    type Tested = Result<(), Box<dyn std::error::Error>>;

    fn a_log(total: &Total) -> Log {
        let about = About {
            provider: "test".to_owned(),
            native_id: None,
            fresh: None,
        };
        Log::new(about, RecordRing::new(MOST_KEPT), Arc::clone(total))
    }

    fn a_record(text: usize) -> String {
        let text = "x".repeat(text);
        format!("{{\"type\":\"prompt\",\"data\":{{\"text\":\"{text}\"}}}}\n")
    }

    const fn operation(number: u16) -> OperationId {
        let [high, low] = number.to_be_bytes();
        OperationId::from_bytes([high, low, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])
    }

    /// The same answer each time, but its question goes with its record, and
    /// all of it once enough came after it.
    #[test]
    fn an_addition_is_remembered_for_a_while() -> Tested {
        let mut log = a_log(&Total::default());
        let asks = br#"{"type":"ask","data":{"id":"q","question":"Go?"}}"#;
        let (first, _) = log.add(operation(0), asks)?;
        assert_eq!(first.asks.as_ref().map(|ask| &*ask.id), Some("q"));
        assert_eq!(log.had(operation(0)), Some(first));
        for number in 1..=REMEMBERED {
            let number = operation(u16::try_from(number)?);
            log.add(number, a_record(0).as_bytes())?;
        }
        assert_eq!(log.had(operation(0)), None);
        let had = log.had(operation(1)).ok_or("the oldest is gone")?;
        assert_eq!(had.seq, 2);
        Ok(())
    }

    /// Whoever adds pays, and what is gone counts no more.
    #[test]
    fn all_logs_together_have_a_bound() -> Tested {
        let total = Total::default();
        let (mut large, mut small) = (a_log(&total), a_log(&total));
        small.add(operation(0), a_record(10).as_bytes())?;
        let four = a_record(15_000).repeat(4);
        for _ in 0..1200 {
            large.add(operation(1), four.as_bytes())?;
        }
        let all = total.load(Ordering::Relaxed);
        assert!((MOST_KEPT - 20_000..=MOST_KEPT).contains(&all), "{all}");
        assert_eq!(small.records.retained(), 1);

        // What goes over an upgrade is counted there, once.
        let next = Total::default();
        let ring = RecordRing::new(MOST_KEPT);
        let read = Log::read(&large.write()?, ring, Arc::clone(&next))?;
        assert_eq!(next.load(Ordering::Relaxed), large.records.bytes());
        assert_eq!(read.page(Read::default())?, large.page(Read::default())?);
        drop(large);
        assert_eq!(total.load(Ordering::Relaxed), small.records.bytes());
        Ok(())
    }
}
