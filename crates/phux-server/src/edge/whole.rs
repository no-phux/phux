//! What a block is a part of. One that no tab may hold, and that is bound to
//! another, is seen and counted as that one: a pane and the session of the
//! agent in it wait once.

use phux_core::block::{Block, MAX_BOUND_DEPTH, Model};

/// The block that this one is a part of, or itself.
#[must_use]
pub fn whole_of<'a>(model: &'a Model, block: &'a Block) -> &'a Block {
    let of = |part: &&'a Block| {
        let bound_to = part.bound_to.filter(|_| !part.facts.placeable)?;
        model.block(bound_to)
    };
    let all = std::iter::successors(Some(block), of);
    all.take(MAX_BOUND_DEPTH).last().unwrap_or(block)
}
