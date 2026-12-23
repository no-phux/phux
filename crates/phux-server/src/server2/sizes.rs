//! How large each block is drawn, and whose word that is.
//!
//! The first client that shows a block sizes it, and the next in line does
//! when that one leaves. Whoever types takes it over. Claiming and pinning a
//! size (`SIZE_CLAIM`) is not here yet.

use std::collections::BTreeMap;

use phux_core::block::BlockKey;
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_resource::creator::Size;

use super::client::Client;
use super::host::Server;
use super::same;

/// A view, by its client and its number.
pub(super) type ViewId = (u32, StreamId);

/// Every view that has a size, by block. The first in a line decides.
#[derive(Debug, Default)]
pub(super) struct Sizes(BTreeMap<BlockKey, Line>);

#[derive(Debug, Default)]
struct Line {
    views: Vec<(ViewId, Size)>,
    /// The size it has.
    now: Option<Size>,
}

impl Sizes {
    pub(super) fn forget(&mut self, block: BlockKey) {
        self.0.remove(&block);
    }
}

impl Server {
    /// A view is drawn this large now.
    pub(super) fn sized(&mut self, block: BlockKey, view: ViewId, size: Size) {
        let line = self.sizes.0.entry(block).or_default();
        match line.views.iter_mut().find(|(of, _)| *of == view) {
            Some((_, had)) => *had = size,
            None => line.views.push((view, size)),
        }
        self.settle_size(block);
    }

    /// Someone types in a view: it is drawn for them.
    pub(super) fn typed_in(&mut self, block: BlockKey, view: ViewId) {
        let Some(line) = self.sizes.0.get_mut(&block) else {
            return;
        };
        let at = line.views.iter().position(|(of, _)| *of == view);
        if let Some(at) = at.filter(|at| *at > 0) {
            let first = line.views.remove(at);
            line.views.insert(0, first);
            self.settle_size(block);
        }
    }

    pub(super) fn unsized_by(&mut self, block: BlockKey, view: ViewId) {
        let Some(line) = self.sizes.0.get_mut(&block) else {
            return;
        };
        let had = line.views.len();
        line.views.retain(|(of, _)| *of != view);
        if line.views.len() < had {
            self.settle_size(block);
        }
    }

    /// Give the block the size its line says, and tell whose it is.
    pub(super) fn settle_size(&mut self, block: BlockKey) {
        let Some(line) = self.sizes.0.get_mut(&block) else {
            return;
        };
        let wanted = line.views.first().map(|(_, size)| *size);
        if let Some(size) = wanted.filter(|size| line.now != Some(*size)) {
            // One that nobody holds now gets its size when it is shown again.
            if self.registry.resize(block, size).is_ok() {
                line.now = Some(size);
            }
        }
        let Some(size) = line.now else {
            return;
        };
        let mut shown: Vec<wire::Kept<wire::ClientRef>> = Vec::new();
        for ((client, _), _) in &line.views {
            let client = self.clients.get(client).map(Client::reference);
            if let Some(client) = client.filter(|new| shown.iter().all(|had| had.id != new.id)) {
                shown.push(client.into());
            }
        }
        let mut shown = shown.into_iter();
        let owner = wire::SizeOwner {
            size: same::size(size).into(),
            owner: shown.next(),
            pinned: false,
            waiting: shown.collect(),
        };
        let news = self.live.size(&self.known, block, owner.into());
        self.announce(&news);
    }
}
