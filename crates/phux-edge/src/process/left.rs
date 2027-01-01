//! Who was invited to one block (`phux pair --only`) has nothing left when it is
//! gone.

use std::collections::BTreeSet;
use std::path::PathBuf;

use phux_core::block::{BlockKey, HostKey};
use phux_protocol::ids::ResourceKey;

use super::edge::Edge;
use super::words::Blocks;
use crate::workload::tickets;

impl Edge {
    /// End whom a block that is not there was all that they had, and everybody
    /// who was invited by the store before this one.
    pub(super) fn ends_who_is_left(&self, blocks: &Blocks) {
        let host = HostKey::from_bytes(*blocks.host.as_bytes());
        self.0.host.set(Some(host));
        let Some((registry, tokens)) = self.records() else {
            return;
        };
        let key = |block: &phux_protocol::v2::BlockKey| BlockKey::from_bytes(*block.as_bytes());
        let there = blocks.there.as_ref();
        let there: Option<BTreeSet<_>> = there.map(|there| there.iter().map(key).collect());
        let dir = self.0.dir.clone();
        // It writes files, and nobody waits for it: what they had is gone.
        tokio::task::spawn_blocking(move || {
            ended(tickets::end_former_guests(&registry, &tokens, &dir, host));
            if let Some(there) = there {
                ended(tickets::end_guests(&registry, &tokens, host, |block| {
                    !there.contains(&block)
                }));
            }
        });
    }

    /// End the links to a block that is gone, and whoever was invited to it.
    /// Whoever looks at it in a browser is told by the watching.
    pub(super) fn ends_with(&self, block: ResourceKey) {
        let tokens = self.0.listening.env.tokens_path();
        // Before it says which blocks there are it has none to say this of.
        let of = self.0.host.get().zip(self.records());
        tokio::task::spawn_blocking(move || {
            if let Err(why) = crate::auth::end_links_to(&tokens, block) {
                tracing::error!(%why, "the links to a block that is gone were not ended");
            }
            if let Some((host, (registry, tokens))) = of {
                let gone = BlockKey::from_bytes(*block.as_bytes());
                ended(tickets::end_guests(&registry, &tokens, host, |block| {
                    block == gone
                }));
            }
        });
    }

    /// Where the paired are, and what the browsers among them come with.
    fn records(&self) -> Option<(PathBuf, PathBuf)> {
        let registry = self.0.policy.workload_registry()?;
        let tokens = self.0.listening.env.tokens_path();
        Some((registry.path().to_owned(), tokens))
    }
}

fn ended(ended: Result<usize, crate::workload::WorkloadError>) {
    match ended {
        Ok(0) => {}
        Ok(ended) => tracing::info!(ended, "guests of what is gone were ended"),
        Err(why) => tracing::error!(%why, "guests of what is gone were not ended"),
    }
}
