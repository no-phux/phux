//! Whether somebody's record still holds, asked for each message.
//!
//! The records are looked at several times a second, and a command that takes one
//! back is done before the next time. What a device sends after that must not
//! arrive, so a message waits while the files are not those that were judged.

use std::cell::RefCell;
use std::path::PathBuf;

use super::edge::Edge;
use crate::policy::WatchedConnection;
use crate::secure_file::{Stamp, seen};
use crate::workload::tickets::guests_path;

/// What one connection is here on the word of.
pub(super) struct Record {
    edge: Edge,
    guest: u64,
    files: Vec<PathBuf>,
    /// As they were before the last judgement that this one waited for.
    judged: RefCell<Option<Vec<Option<Stamp>>>>,
}

impl Record {
    pub(super) fn of(edge: &Edge, guest: u64, proof: &WatchedConnection) -> Self {
        let mut files = Vec::new();
        if let Some(registry) = edge.0.policy.workload_registry() {
            files.push(registry.path().to_owned());
            files.push(guests_path(registry.path()));
        }
        files.extend(proof.bearer.iter().map(|one| one.store().path().to_owned()));
        Self {
            edge: edge.clone(),
            guest,
            files,
            judged: RefCell::new(None),
        }
    }

    /// Whether they may stay, by the files as they are now.
    pub(super) async fn holds(&self) -> bool {
        let now: Vec<_> = self.files.iter().map(|file| seen(file)).collect();
        if self.judged.borrow().as_ref() != Some(&now) {
            self.edge.judges_again().await;
            self.judged.replace(Some(now));
        }
        self.edge.whose(self.guest).is_some()
    }
}
