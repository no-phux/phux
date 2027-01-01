//! How large each block is drawn, and whose word that is.
//!
//! The first client that shows a block sizes it, and the next in line does
//! when that one leaves. Whoever types takes it over, unless it is
//! pinned. `SIZE_CLAIM` does the same without typing, and pins it. A view that
//! gives way, as a phone's does, sizes it only while no other is there, however
//! much is typed in it, until its client claims the size.
//!
//! When nobody is left, a block keeps the size it had, unless it is too small
//! to read anything in: then it goes back to the one before.

use std::collections::BTreeMap;

use phux_core::block::BlockKey;
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::Hold;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{Size, SizeUnit};

use super::client::Client;
use super::host::Server;
use super::same;
use crate::edge::No;

/// How dense a display may be, in percent.
const SCALES: std::ops::RangeInclusive<u16> = 50..=400;

/// The columns and rows of a block that nobody has shown yet.
pub(super) const UNSEEN: (u16, u16) = (80, 24);

/// The least that something can be read in, across and down.
const fn least(unit: SizeUnit) -> (u32, u32) {
    match unit {
        SizeUnit::None => (0, 0),
        SizeUnit::Cells => (10, 2),
        SizeUnit::Pixels => (80, 32),
    }
}

const fn is_readable(size: Size) -> bool {
    let (width, height) = least(size.unit);
    size.width >= width && size.height >= height
}

/// What a block has that was never shown at a size to read it in.
fn unseen(size: Size) -> Size {
    let (width, height) = (UNSEEN.0.into(), UNSEEN.1.into());
    match size.unit {
        SizeUnit::Cells => Size {
            width,
            height,
            ..size
        },
        SizeUnit::None | SizeUnit::Pixels => size,
    }
}

/// A size a block of this unit can have.
pub(super) fn fits(size: Size, unit: SizeUnit) -> Result<Size, No> {
    let fits = size.unit == unit
        && (1..=10_000).contains(&size.width)
        && (1..=10_000).contains(&size.height)
        && size
            .scale
            .is_none_or(|scale| unit == SizeUnit::Pixels && SCALES.contains(&scale));
    fits.then_some(size).ok_or_else(wrong_size)
}

pub(super) fn wrong_size() -> No {
    No::new(
        ErrorCode::InvalidCommand,
        "wrong_size",
        "that is no size for it",
    )
}

/// A view, by its client and its number.
pub(super) type ViewId = (u32, StreamId);

/// Every view that has a size, by block. The first in a line that doesn't give
/// way decides.
#[derive(Debug, Default)]
pub(super) struct Sizes(BTreeMap<BlockKey, Line>);

#[derive(Debug, Default)]
struct Line {
    /// Where someone typed last is the first.
    views: Vec<Shown>,
    /// Whether typing elsewhere leaves the size as it is.
    is_pinned: bool,
    /// The size it has.
    now: Option<Size>,
    /// The size it has once nobody shows it.
    keeps: Option<Size>,
    /// How many sizes it has had.
    count: u64,
    /// Everybody is still to get a picture at the last of them.
    is_due: bool,
}

/// A view that has a size.
#[derive(Debug)]
struct Shown {
    view: ViewId,
    size: Size,
    /// As it was opened.
    gives_way: bool,
    /// Its client claimed the size, so it doesn't.
    is_claimed: bool,
}

impl Shown {
    const fn client(&self) -> u32 {
        self.view.0
    }

    const fn yields(&self) -> bool {
        self.gives_way && !self.is_claimed
    }
}

impl Line {
    /// Whose size it has.
    fn owner(&self) -> Option<&Shown> {
        let stays = self.views.iter().find(|one| !one.yields());
        stays.or_else(|| self.views.first())
    }

    fn owner_client(&self) -> Option<u32> {
        self.owner().map(Shown::client)
    }

    /// The size it is to have.
    fn wanted(&mut self) -> Option<Size> {
        let Some(owner) = self.owner() else {
            return self.keeps.or_else(|| self.now.map(unseen));
        };
        let (size, is_claimed) = (owner.size, owner.is_claimed);
        if is_claimed || is_readable(size) {
            self.keeps = Some(size);
        }
        Some(size)
    }
}

impl Sizes {
    /// Where a client stands in the line of a block: whoever typed there last is
    /// the first.
    pub(super) fn place_of(&self, block: BlockKey, client: u32) -> usize {
        let line = self.0.get(&block).map(|line| line.views.iter());
        let at = line.and_then(|mut line| line.position(|one| one.client() == client));
        at.unwrap_or(usize::MAX)
    }

    /// What each block goes back to once nobody shows it.
    pub(super) fn kept(&self) -> impl Iterator<Item = (BlockKey, Size)> {
        let lines = self.0.iter();
        lines.filter_map(|(block, line)| Some((*block, line.keeps?)))
    }

    /// Know that again, of a server before this one.
    pub(super) fn remember(&mut self, kept: Vec<(BlockKey, Size)>) {
        for (block, size) in kept {
            self.0.entry(block).or_default().keeps = Some(size);
        }
    }

    /// How many sizes a block has had.
    pub(super) fn count(&self, block: BlockKey) -> u64 {
        self.0.get(&block).map_or(0, |line| line.count)
    }

    /// The same while everybody is still to get a picture at the last one.
    pub(super) fn due(&self, block: BlockKey) -> Option<u64> {
        let line = self.0.get(&block).filter(|line| line.is_due);
        line.map(|line| line.count)
    }

    /// Everybody got that picture.
    pub(super) fn drawn(&mut self, block: BlockKey) {
        if let Some(line) = self.0.get_mut(&block) {
            line.is_due = false;
        }
    }

    pub(super) fn forget(&mut self, block: BlockKey) {
        self.0.remove(&block);
    }
}

impl Server {
    /// A view is drawn this large now.
    pub(super) fn sized(&mut self, block: BlockKey, view: ViewId, size: Size) {
        let of = self.views.all.get(&view);
        let gives_way = of.is_some_and(|view| view.gives_way);
        let line = self.sizes.0.entry(block).or_default();
        match line.views.iter_mut().find(|one| one.view == view) {
            Some(had) => had.size = size,
            None => line.views.push(Shown {
                view,
                size,
                gives_way,
                is_claimed: false,
            }),
        }
        self.settle_size(block);
    }

    /// Someone types in a view: it is drawn for them.
    pub(super) fn typed_in(&mut self, block: BlockKey, view: ViewId) {
        let Some(line) = self.sizes.0.get_mut(&block) else {
            return;
        };
        // Another view of the same client may type: it is pinned for them.
        let is_theirs = line.owner_client().is_none_or(|owner| owner == view.0);
        let at = line.views.iter().position(|one| one.view == view);
        if let Some(at) = at.filter(|at| *at > 0 && (is_theirs || !line.is_pinned)) {
            line.views[..=at].rotate_right(1);
            self.settle_size(block);
        }
    }

    /// A client says what it wants with the size. `false`: it does not show
    /// the block at a size of its own, so it has nothing to give it.
    pub(super) fn claimed(&mut self, block: BlockKey, client: u32, claim: Hold) -> bool {
        let Some(line) = self.sizes.0.get_mut(&block) else {
            return false;
        };
        let is_owner = line.owner_client() == Some(client);
        let theirs = |one: &Shown| one.client() == client;
        let Some(at) = line.views.iter().position(theirs) else {
            return false;
        };
        match claim {
            Hold::Take | Hold::Pin => {
                line.views[at].is_claimed = true;
                line.views[..=at].rotate_right(1);
                line.is_pinned = claim == Hold::Pin || (is_owner && line.is_pinned);
            }
            Hold::Release => {
                // Behind everyone else, whom it leaves in their order.
                line.views.sort_by_key(theirs);
                for one in line.views.iter_mut().filter(|one| theirs(one)) {
                    one.is_claimed = false;
                }
                line.is_pinned &= !is_owner;
            }
            Hold::Unpin => line.is_pinned &= !is_owner,
            Hold::Other(_) => return false,
        }
        self.settle_size(block);
        true
    }

    pub(super) fn unsized_by(&mut self, block: BlockKey, view: ViewId) {
        let Some(line) = self.sizes.0.get_mut(&block) else {
            return;
        };
        let had = (line.views.len(), line.owner_client());
        line.views.retain(|one| one.view != view);
        if line.views.len() < had.0 {
            // A pin goes with whoever it is for.
            line.is_pinned &= line.owner_client() == had.1;
            self.settle_size(block);
        }
    }

    /// Give the block the size it has, to a creator that may not know it.
    pub(super) fn size_again(&mut self, block: BlockKey) {
        if let Some(size) = self.sizes.0.get(&block).and_then(|line| line.now) {
            // One that is away again hears it when it is back.
            drop(self.registry.resize(block, size));
        }
    }

    /// Give the block the size its line says, and tell whose it is.
    pub(super) fn settle_size(&mut self, block: BlockKey) {
        let Some(line) = self.sizes.0.get_mut(&block) else {
            return;
        };
        if let Some(size) = line.wanted().filter(|size| line.now != Some(*size)) {
            // One that nobody holds now gets its size when it is shown again.
            if self.registry.resize(block, size).is_ok() {
                line.now = Some(size);
                line.count += 1;
                line.is_due = true;
            }
        }
        let Some(size) = line.now else {
            return;
        };
        let mut shown: Vec<wire::Kept<wire::ClientRef>> = Vec::new();
        let others = line.views.iter().map(Shown::client);
        for client in line.owner_client().into_iter().chain(others) {
            let client = self.clients.get(&client).map(Client::reference);
            if let Some(client) = client.filter(|new| shown.iter().all(|had| had.id != new.id)) {
                shown.push(client.into());
            }
        }
        let mut shown = shown.into_iter();
        let owner = wire::SizeOwner {
            size: same::size(size).into(),
            owner: shown.next(),
            pinned: line.is_pinned,
            waiting: shown.collect(),
        };
        let news = self.live.size(&self.known, block, owner.into());
        self.announce(&news);
    }
}

#[cfg(test)]
mod tests {
    use super::fits;
    use phux_resource::creator::{Size, SizeUnit};

    const fn size(unit: SizeUnit, scale: Option<u16>) -> Size {
        Size {
            width: 1600,
            height: 1000,
            unit,
            cell: None,
            scale,
        }
    }

    #[test]
    fn only_a_size_in_pixels_says_how_dense_the_display_is() {
        let fit = |unit, scale| fits(size(unit, scale), unit).is_ok();
        assert_eq!(
            [None, Some(50), Some(200), Some(400)].map(|scale| fit(SizeUnit::Pixels, scale)),
            [true; 4]
        );
        assert_eq!(
            [0, 49, 401].map(|scale| fit(SizeUnit::Pixels, Some(scale))),
            [false; 3]
        );
        assert!(fit(SizeUnit::Cells, None) && !fit(SizeUnit::Cells, Some(100)));
    }
}
