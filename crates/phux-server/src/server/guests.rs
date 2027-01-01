//! Who was invited to one block (`phux pair --only`) has nothing left when it is
//! gone. A block that was closed is there until that can't be undone any more.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use phux_core::block::{BlockKey, Event};

use super::host::Server;
use super::listeners;
use crate::policy::PolicyEngine;
use crate::runtime::Listening;
use crate::workload::tickets;

impl Server {
    /// Know who is paired, and end the guests of what is gone.
    pub(super) fn reads_who_is_paired(
        &mut self,
        policy: &dyn PolicyEngine,
        listening: Option<&Listening>,
        dir: &Path,
    ) {
        let around = self.registry.around_mut();
        around.records = policy.workload_registry();
        around.tokens = listeners::tokens_path(listening);
        self.end_left_guests(dir);
    }

    /// Take back what they have who were invited to a block that has just left.
    pub(super) fn end_guests(&self, events: &[Event]) {
        let left = events.iter().filter_map(|event| match event {
            Event::Left(block, _) => Some(*block),
            _ => None,
        });
        let left: BTreeSet<_> = left.collect();
        if !left.is_empty() {
            self.end_guests_where(move |block| left.contains(&block));
        }
    }

    /// The same for blocks that left while no server ran, or when one ended.
    /// Whoever was invited to what the server in `dir` was before has nothing
    /// left either.
    fn end_left_guests(&self, dir: &Path) {
        self.end_former_guests(dir);
        let there: BTreeSet<_> = self.known.blocks().map(|block| block.key).collect();
        self.end_guests_where(move |block| !there.contains(&block));
    }

    /// Where the paired are, and what the browsers among them come with.
    fn guests_files(&self) -> Option<(PathBuf, PathBuf)> {
        let around = self.registry.around();
        let records = around.records.as_ref()?;
        Some((records.path().to_owned(), around.tokens.clone()))
    }

    fn end_former_guests(&self, dir: &Path) {
        let Some((registry, tokens)) = self.guests_files() else {
            return;
        };
        let dir = dir.to_owned();
        let host = self.known.host();
        tokio::task::spawn_blocking(move || {
            match tickets::end_former_guests(&registry, &tokens, &dir, host) {
                Ok(0) => {}
                Ok(ended) => {
                    tracing::info!(ended, "guests of the store before this one were ended");
                }
                Err(why) => tracing::error!(%why, "guests of the store before were not ended"),
            }
        });
    }

    fn end_guests_where(&self, is_gone: impl Fn(BlockKey) -> bool + Send + 'static) {
        let Some((registry, tokens)) = self.guests_files() else {
            return;
        };
        let host = self.known.host();
        // It writes files, and nobody waits for it: the block they had is gone.
        tokio::task::spawn_blocking(move || {
            match tickets::end_guests(&registry, &tokens, host, is_gone) {
                Ok(0) => {}
                Ok(ended) => tracing::info!(ended, "guests of a block that is gone were ended"),
                Err(why) => tracing::error!(%why, "guests of a block that is gone were not ended"),
            }
        });
    }
}
