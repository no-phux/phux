//! Who was invited to one block (`phux pair --only`) has nothing left when it is
//! gone. A block that was closed is there until that can't be undone any more.

use std::collections::BTreeSet;

use phux_core::block::{BlockKey, Event};

use super::host::Server;
use crate::workload::tickets;

impl Server {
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
    pub(super) fn end_left_guests(&self) {
        let there: BTreeSet<_> = self.known.blocks().map(|block| block.key).collect();
        self.end_guests_where(move |block| !there.contains(&block));
    }

    fn end_guests_where(&self, is_gone: impl Fn(BlockKey) -> bool + Send + 'static) {
        let Some(records) = &self.registry.around().records else {
            return;
        };
        let registry = records.path().to_owned();
        let host = self.known.host();
        // It writes files, and nobody waits for it: the block they had is gone.
        tokio::task::spawn_blocking(
            move || match tickets::end_guests(&registry, host, is_gone) {
                Ok(0) => {}
                Ok(ended) => tracing::info!(ended, "guests of a block that is gone were ended"),
                Err(why) => tracing::error!(%why, "guests of a block that is gone were not ended"),
            },
        );
    }
}
