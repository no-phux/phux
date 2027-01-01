//! What the edge saw, for the log that the server keeps.
//!
//! That log has one writer and one key, and both are the server's. Anybody can
//! be refused as often as they like, so the same refusal is told once and then
//! counted: a stranger fills neither the words nor the log.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::json;
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::audit::{Entry, Kind};

/// How long the same refusal is only counted.
const COUNTS_FOR: Duration = Duration::from_secs(60);

/// How many different ones are told in that time. The rest are counted as one.
const DIFFERENT: usize = 64;

/// It, until it is told.
#[derive(Debug, Clone, Default)]
pub struct Seen(Arc<(Mutex<Folded>, Notify)>);

#[derive(Debug, Default)]
struct Folded {
    ready: VecDeque<Entry>,
    /// By who and why, with how often it came again.
    refused: BTreeMap<String, (Entry, u64)>,
    /// One of those that came when there were too many, and how many did.
    rest: Option<(Entry, u64)>,
    /// When the counts are told.
    due: Option<Instant>,
}

impl Seen {
    /// Gather all that this process would write in the log. It has to begin
    /// before the records are read for the first time: what changes in them is
    /// told from there.
    #[must_use]
    pub fn begins() -> Self {
        let seen = Self::default();
        let to = seen.clone();
        crate::audit::tell(move |entry| to.add(entry));
        seen
    }

    fn folded(&self) -> MutexGuard<'_, Folded> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn add(&self, entry: Entry) {
        self.folded().add(entry);
        self.0.1.notify_one();
    }

    /// The next to tell. Nothing is lost when this is dropped while it waits.
    pub(super) async fn next(&self) -> Entry {
        loop {
            let due = {
                let mut folded = self.folded();
                if folded.due.is_some_and(|due| due <= Instant::now()) {
                    folded.settle();
                }
                if let Some(entry) = folded.ready.pop_front() {
                    return entry;
                }
                folded.due
            };
            let is_due = async {
                match due {
                    Some(due) => tokio::time::sleep_until(due).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = self.0.1.notified() => {}
                () = is_due => {}
            }
        }
    }

    /// All that is left, also what is only counted.
    pub(super) fn rest(&self) -> VecDeque<Entry> {
        let mut folded = self.folded();
        folded.settle();
        std::mem::take(&mut folded.ready)
    }
}

impl Folded {
    fn add(&mut self, entry: Entry) {
        if entry.kind != Kind::ConnectionRefused {
            return self.ready.push_back(entry);
        }
        self.due.get_or_insert_with(|| Instant::now() + COUNTS_FOR);
        let key = json!([entry.actor, entry.action, entry.detail]).to_string();
        if let Some((_, times)) = self.refused.get_mut(&key) {
            *times += 1;
        } else if self.refused.len() < DIFFERENT {
            self.refused.insert(key, (entry.clone(), 0));
            self.ready.push_back(entry);
        } else {
            let (_, times) = self.rest.get_or_insert_with(|| {
                let detail = json!({ "source": null, "reason": "many" });
                (Entry { detail, ..entry }, 0)
            });
            *times += 1;
        }
    }

    /// Tell the counts, and start again.
    fn settle(&mut self) {
        self.due = None;
        let refused = std::mem::take(&mut self.refused).into_values();
        for (mut entry, times) in refused.chain(self.rest.take()) {
            if times > 0 {
                entry.detail["times"] = times.into();
                self.ready.push_back(entry);
            }
        }
    }
}
