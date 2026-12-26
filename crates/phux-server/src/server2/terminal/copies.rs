//! What terminals are, in the file of an upgrade, before anybody has to wait
//! for it.
//!
//! A long history takes a while to write and to read. So all terminals are
//! copied while the server still serves, and once it stops only those are
//! written again that changed since. The next server shows what was seen last
//! at once, and reads the history out of the file later.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt as _;
use std::sync::{Arc, Mutex};

use phux_core::block::{BlockKey, Opaque, RunId};
use phux_terminal_api::handoff::{EngineCopy, ProcessHandoff, StoredEngine};
use serde::{Deserialize, Serialize};

use super::carry::Head;
use super::{Terminals, lock};

type Key = (BlockKey, RunId);

/// Where an [`EngineCopy`] is in the file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Place {
    at: u64,
    parts: Vec<u32>,
    /// The next program has read it already.
    #[serde(default)]
    pub(super) tried: bool,
}

impl Place {
    pub(super) fn stored(&self, file: &Arc<File>) -> StoredEngine {
        StoredEngine {
            file: file.clone(),
            at: self.at,
            parts: self.parts.clone().into_iter(),
        }
    }
}

/// The file, and every terminal that is in it.
#[derive(Debug)]
pub(in crate::server2) struct Copies {
    file: Arc<File>,
    all: Mutex<All>,
}

#[derive(Debug)]
struct All {
    end: u64,
    places: BTreeMap<Key, Place>,
}

impl Copies {
    /// They go into `file` from `end` on.
    pub(in crate::server2) fn new(file: File, end: u64) -> Self {
        let places = BTreeMap::new();
        Self {
            file: Arc::new(file),
            all: Mutex::new(All { end, places }),
        }
    }

    pub(in crate::server2) fn file(&self) -> &File {
        &self.file
    }

    /// Where nothing was written yet.
    pub(in crate::server2) fn end(&self) -> u64 {
        lock(&self.all).end
    }

    pub(super) fn place(&self, key: Key) -> Option<Place> {
        lock(&self.all).places.get(&key).cloned()
    }

    pub(super) fn has(&self, key: Key) -> bool {
        lock(&self.all).places.contains_key(&key)
    }

    pub(super) async fn add(&self, key: Key, copy: EngineCopy) -> io::Result<Place> {
        let at = {
            let mut all = lock(&self.all);
            // The one before is another terminal by now.
            all.places.remove(&key);
            let at = all.end;
            all.end += copy.bytes.len() as u64;
            at
        };
        let place = Place {
            at,
            parts: copy.parts,
            tried: false,
        };
        let file = self.file.clone();
        let written = tokio::task::spawn_blocking(move || file.write_all_at(&copy.bytes, at));
        written.await.map_err(io::Error::other)??;
        lock(&self.all).places.insert(key, place.clone());
        Ok(place)
    }

    /// The next program has read all that are there.
    pub(in crate::server2) fn are_tried(&self) {
        for place in lock(&self.all).places.values_mut() {
            place.tried = true;
        }
    }
}

impl Terminals {
    /// Copy every terminal that changed since it was copied last, one after
    /// the other: a key waits for one of them at most. Gives what each carries,
    /// for the next program to try.
    pub(in crate::server2) async fn copy_ahead(&self, copies: &Copies) -> Vec<Opaque> {
        let runs: Vec<_> = lock(&self.runs).values().cloned().collect();
        let mut carried = Vec::new();
        for run in runs {
            let is_there = copies.has(run.key());
            // Nothing is there of one that just ended, or did not change.
            let Some(mut handoff) = run.copy(is_there).await else {
                continue;
            };
            let Some(engine) = handoff.engine.take() else {
                continue;
            };
            match copies.add(run.key(), engine).await {
                Ok(place) => carried.extend(try_out(&handoff, place)),
                Err(why) => tracing::warn!(%why, "a terminal is not copied ahead"),
            }
        }
        carried
    }
}

fn try_out(handoff: &ProcessHandoff, place: Place) -> Option<Opaque> {
    Head::of(handoff, Some(place)).write(handoff).ok()
}
