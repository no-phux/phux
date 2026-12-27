//! What 1.x stored, read as the block model of 2.0. `migrate` takes it from here.

mod given;
mod take;
#[cfg(test)]
mod tests;

pub(crate) use take::give_tags;
pub(crate) use take::tab_key;
pub(crate) use take::{block_key, take};
