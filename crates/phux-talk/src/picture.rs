//! What a talk shows, kept within its limits, and what of it was not told yet.
//!
//! What changes twice before it is told is told once, so news never pile up.

use std::mem;

use phux_protocol::v2::talk::{
    Add, Change, Cut, Entry, MAX_CHUNK_BYTES, MAX_CUT_BYTES, MAX_ENTRIES, MAX_TEXT_BYTES, State,
};

use crate::words;

/// Room in a cut and in a chunk for what is not an entry: its state and the
/// names of its fields.
const AROUND: usize = 4 * 1024;

/// All there is of a talk.
#[derive(Debug, Default)]
pub(crate) struct Picture {
    held: Vec<Held>,
    older: bool,
    state: State,
    /// Entries that are told and gone.
    drops: Vec<String>,
    older_told: bool,
    state_told: State,
}

#[derive(Debug)]
struct Held {
    entry: Entry,
    /// How large it is as JSON.
    bytes: usize,
    told: Told,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// Nobody heard of it.
    No,
    /// They know another one of this name.
    Old,
    /// They know it with this much of its text.
    Upto(usize),
}

impl Picture {
    /// The entry of this name.
    pub(crate) fn get(&self, id: &str) -> Option<&Entry> {
        let held = self.held.iter().rfind(|held| held.entry.id == id);
        held.map(|held| &held.entry)
    }

    pub(crate) fn set_state(&mut self, state: State) {
        self.state = state;
    }

    pub(crate) const fn state(&self) -> &State {
        &self.state
    }

    /// Forget everything but the state, and begin anew with `entries`, the
    /// oldest first.
    pub(crate) fn begin(&mut self, entries: Vec<Entry>, older: bool) {
        *self = Self {
            older,
            state: mem::take(&mut self.state),
            ..Self::default()
        };
        for entry in entries {
            self.put(entry);
        }
    }

    /// Put an entry where [`Cut::take`] puts it.
    pub(crate) fn put(&mut self, entry: Entry) {
        let at = self.held.iter().rposition(|h| h.entry.id == entry.id);
        let bytes = size(&entry);
        let mut told = Told::No;
        if let Some(had) = at.and_then(|at| self.held.get_mut(at)) {
            if had.entry == entry {
                return;
            }
            if had.told != Told::No {
                told = Told::Old;
            }
            if had.entry.queued == entry.queued {
                *had = Held { entry, bytes, told };
                self.keep_limits();
                return;
            }
        }
        self.held.retain(|had| had.entry.id != entry.id);
        let waiting = self.held.iter().rev().take_while(|had| had.entry.queued);
        let behind = if entry.queued { 0 } else { waiting.count() };
        let at = self.held.len() - behind;
        self.held.insert(at, Held { entry, bytes, told });
        self.keep_limits();
    }

    /// Put more text at the end of an entry, as far as there is room.
    pub(crate) fn add(&mut self, id: &str, text: &str) {
        let Some(held) = self.held.iter_mut().rfind(|held| held.entry.id == id) else {
            return;
        };
        if held.entry.truncated {
            return;
        }
        held.entry.text.push_str(text);
        held.bytes += words::written(text);
        if words::clip(&mut held.entry.text, MAX_TEXT_BYTES) {
            held.entry.truncated = true;
            held.bytes = size(&held.entry);
            if held.told != Told::No {
                held.told = Told::Old;
            }
        }
        self.keep_limits();
    }

    pub(crate) fn drop(&mut self, id: &str) {
        let Some(at) = self.held.iter().rposition(|held| held.entry.id == id) else {
            return;
        };
        self.remove(at);
    }

    /// Whether more of something is to come.
    pub(crate) fn is_open(&self) -> bool {
        let mut entries = self.held.iter().map(|held| &held.entry);
        entries.any(|entry| !entry.is_final && !entry.queued)
    }

    /// Take in the newest entries, read anew. False when they are not the end
    /// of what is here: then all has to be read anew.
    pub(crate) fn newest(&mut self, entries: Vec<Entry>) -> bool {
        let stands = |entry: &Entry| self.get(&entry.id).is_some_and(|had| !had.queued);
        let known: Vec<_> = entries.iter().map(stands).collect();
        let empty = self.held.iter().all(|held| held.entry.queued);
        let first = known.iter().position(|known| *known);
        let skip = match first {
            None if empty && !self.older => 0,
            // The limits may have cost the ones before it.
            Some(first) if first == 0 || self.older => first,
            _ => return false,
        };
        let mut rest = known.iter().skip(skip).skip_while(|known| **known);
        if rest.any(|known| *known) {
            return false;
        }
        for entry in entries.into_iter().skip(skip) {
            self.put(entry);
        }
        true
    }

    fn remove(&mut self, at: usize) {
        let held = self.held.remove(at);
        if held.told != Told::No {
            self.drops.push(held.entry.id);
        }
    }

    fn keep_limits(&mut self) {
        let mut bytes: usize = self.held.iter().map(|held| held.bytes).sum();
        while self.held.len() > MAX_ENTRIES || bytes > MAX_CUT_BYTES - AROUND {
            bytes -= self.held.first().map_or(bytes, |held| held.bytes);
            self.remove(0);
            self.older = true;
        }
    }

    /// Whether there is something to tell.
    pub(crate) fn has_news(&self) -> bool {
        !self.drops.is_empty()
            || self.older != self.older_told
            || self.state != self.state_told
            || self.held.iter().any(|held| !held.is_told())
    }

    /// All of it, told now.
    pub(crate) fn cut(&mut self) -> Cut {
        self.drops.clear();
        self.older_told = self.older;
        self.state_told = self.state.clone();
        for held in &mut self.held {
            held.told = Told::Upto(held.entry.text.len());
        }
        Cut {
            entries: self.held.iter().map(|held| held.entry.clone()).collect(),
            older: self.older,
            state: self.state.clone(),
        }
    }

    /// What is to tell, as much as goes into one chunk, told now. Asked again
    /// it gives the rest, and nothing at the end.
    pub(crate) fn changes(&mut self) -> Vec<Change> {
        let mut changes: Vec<_> = mem::take(&mut self.drops)
            .into_iter()
            .map(Change::Drop)
            .collect();
        if self.older != self.older_told {
            self.older_told = self.older;
            changes.push(Change::Older(self.older));
        }
        if self.state != self.state_told {
            self.state_told = self.state.clone();
            changes.push(Change::State(self.state.clone()));
        }
        // Names are short, so two hundred of them take less than their room.
        let told: usize = changes.iter().map(change_size).sum();
        let mut room = (MAX_CHUNK_BYTES - AROUND).saturating_sub(told);
        for held in self.held.iter_mut().filter(|held| !held.is_told()) {
            let change = held.change();
            let Some(left) = room.checked_sub(change_size(&change)) else {
                break;
            };
            room = left;
            held.told = Told::Upto(held.entry.text.len());
            changes.push(change);
        }
        changes
    }
}

impl Held {
    fn is_told(&self) -> bool {
        self.told == Told::Upto(self.entry.text.len())
    }

    fn change(&self) -> Change {
        let more = match self.told {
            Told::Upto(told) => self.entry.text.get(told..),
            Told::No | Told::Old => None,
        };
        more.map_or_else(
            || Change::Put(self.entry.clone()),
            |more| {
                Change::Add(Add {
                    id: self.entry.id.clone(),
                    text: more.to_owned(),
                })
            },
        )
    }
}

/// With the comma behind it.
fn size(entry: &Entry) -> usize {
    serde_json::to_vec(entry).map_or(MAX_CUT_BYTES, |json| json.len() + 1)
}

fn change_size(change: &Change) -> usize {
    serde_json::to_vec(change).map_or(MAX_CHUNK_BYTES, |json| json.len() + 1)
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
