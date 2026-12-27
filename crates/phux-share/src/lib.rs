//! Shared folders as blocks.
//!
//! A share is a block whose creator is [`CREATOR`]. Whoever may see the block
//! may read the folder, and whoever may type into it may write there. The
//! server compares that before a call comes here (`declare`), so nothing here
//! asks who somebody is, and no part of the server knows what a share is.
//!
//! - [`words`]: what is asked and answered, for whoever asks.
//! - `folder`: reading and writing, and which paths there are.
//! - `trash`: what was removed.
//! - `grep`: looking for text.
//! - `changes`: what became of the files, also from outside of phux.
//! - `creator`: the block.
//!
//! No path leaves the folder. Each is walked from a descriptor of the folder,
//! one name at a time and never through a link (`phux-beneath`).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod changes;
mod creator;
mod declare;
mod folder;
mod grep;
#[cfg(test)]
mod tests;
mod trash;
pub mod words;

pub use creator::Shares;
pub use declare::declaration;
pub use words::{CREATOR, FLAVOR, JSON, WITH_BYTES};
