//! In-memory folding of local owner read activity into per-minute
//! `command.summary` audit records (`docs/security.md#audit-log`).

use std::collections::BTreeMap;

use phux_config::AuditReads;

use super::{AuditActor, Entry, Kind, Outcome, RecordClass, is_local_owner};

/// Maximum distinct `(client, action, target)` buckets kept in one minute
/// window before forcing an early flush so memory stays bounded.
pub(super) const MAX_SUMMARY_BUCKETS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct SummaryKey {
    client: Option<String>,
    action: String,
    target: Option<String>,
}

#[derive(Debug, Clone)]
struct SummaryBucket {
    count: u64,
    first_ts: String,
    last_ts: String,
}

/// Accumulates local owner read records for the active minute window and
/// drains them into `command.summary` entries on minute rollover or shutdown.
#[derive(Debug, Default)]
pub(super) struct ReadFolder {
    window_minute: Option<i64>,
    buckets: BTreeMap<SummaryKey, SummaryBucket>,
    /// How often they were drained, and how often something was put there.
    drained: u64,
    recorded: u64,
}

impl ReadFolder {
    /// Whether `entry` should be folded instead of written immediately.
    #[must_use]
    pub(super) fn should_fold(reads: AuditReads, entry: &Entry) -> bool {
        reads == AuditReads::Summary
            && entry.outcome == Outcome::Allowed
            && entry.kind != Kind::CommandSummary
            && is_local_owner(&entry.actor)
            && entry.class() == RecordClass::Read
    }

    /// Drain all buckets when `now` has moved past the active minute window.
    pub(super) fn drain_if_due(&mut self, now: jiff::Timestamp) -> Vec<Entry> {
        let current = minute_bucket(now);
        if self.window_minute.is_some_and(|window| window != current) {
            return self.drain_all();
        }
        Vec::new()
    }

    /// How often all was drained, and how often something was recorded.
    pub(super) const fn times(&self) -> (u64, u64) {
        (self.drained, self.recorded)
    }

    /// Drain every pending bucket in deterministic key order.
    pub(super) fn drain_all(&mut self) -> Vec<Entry> {
        self.window_minute = None;
        self.drained += 1;
        std::mem::take(&mut self.buckets)
            .into_iter()
            .map(|(key, bucket)| summary_entry(key, &bucket))
            .collect()
    }

    /// Fold one local owner read at `now`. Returns any summaries that had to
    /// flush before recording this event (minute rollover or bucket cap).
    pub(super) fn record(
        &mut self,
        entry: &Entry,
        client: Option<String>,
        now: jiff::Timestamp,
    ) -> Vec<Entry> {
        let mut flushed = self.drain_if_due(now);
        let key = SummaryKey {
            client,
            action: summary_action(entry.kind, &entry.action),
            target: entry.target.clone(),
        };
        if !self.buckets.contains_key(&key) && self.buckets.len() >= MAX_SUMMARY_BUCKETS {
            flushed.extend(self.drain_all());
        }
        self.recorded += 1;
        let ts = format_ts(now);
        self.window_minute = Some(minute_bucket(now));
        self.buckets
            .entry(key)
            .and_modify(|bucket| {
                bucket.count = bucket.count.saturating_add(1);
                bucket.last_ts.clone_from(&ts);
            })
            .or_insert_with(|| SummaryBucket {
                count: 1,
                first_ts: ts.clone(),
                last_ts: ts,
            });
        flushed
    }
}

pub(crate) fn format_ts(ts: jiff::Timestamp) -> String {
    format!("{ts:.3}")
}

fn minute_bucket(ts: jiff::Timestamp) -> i64 {
    ts.as_second().div_euclid(60)
}

fn summary_action(kind: Kind, action: &str) -> String {
    match kind {
        Kind::ConnectionOpen => "connection.open".to_owned(),
        Kind::ConnectionClose => "connection.close".to_owned(),
        _ => action.to_owned(),
    }
}

fn summary_entry(key: SummaryKey, bucket: &SummaryBucket) -> Entry {
    Entry {
        kind: Kind::CommandSummary,
        actor: AuditActor::server(),
        action: key.action,
        target: key.target,
        outcome: Outcome::Allowed,
        detail: serde_json::json!({
            "client": key.client,
            "count": bucket.count,
            "first_ts": bucket.first_ts,
            "last_ts": bucket.last_ts,
        }),
    }
}
